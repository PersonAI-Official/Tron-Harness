use std::{
    collections::HashSet,
    fs,
    path::Path,
    sync::{Arc, Mutex},
};

use grafeo::{GrafeoDB, Session};

use crate::domain::graph::ResolvedGraphScope;

pub(crate) const GRAPH_NODE_LABEL: &str = "TronGraphNode";
pub(crate) const ONTOLOGY_RESOURCE_LABEL: &str = "TronOntologyResource";

const NODE_CODE_INDEX: &str = "idx_tron_node_code";
const NODE_SCOPE_INDEX: &str = "idx_tron_node_scope";
const ONTOLOGY_CODE_INDEX: &str = "idx_tron_ontology_code";
const ONTOLOGY_TARGET_INDEX: &str = "idx_tron_ontology_target";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrafeoAdapterConfig {
    pub storage_path: String,
}

#[derive(Clone)]
pub struct GrafeoStoreCore {
    database: Arc<GrafeoDB>,
    rag_write_gate: Arc<Mutex<()>>,
    bootstrapped_schemas: Arc<Mutex<HashSet<String>>>,
    bootstrapped_graphs: Arc<Mutex<HashSet<String>>>,
}

impl GrafeoStoreCore {
    pub fn connect(config: GrafeoAdapterConfig) -> Result<Self, grafeo::Error> {
        let database = open_database(&config.storage_path)?;
        let core = Self {
            database: Arc::new(database),
            rag_write_gate: Arc::new(Mutex::new(())),
            bootstrapped_schemas: Arc::new(Mutex::new(HashSet::new())),
            bootstrapped_graphs: Arc::new(Mutex::new(HashSet::new())),
        };
        core.migrate_legacy_scope()?;
        Ok(core)
    }

    // Run before serving requests. Each graph commits independently, so an interrupted
    // migration can be retried without exposing a partially migrated graph.
    fn migrate_legacy_scope(&self) -> Result<(), grafeo::Error> {
        let mut session = self.session();
        let mut pending = Vec::new();
        for schema in self.schema_names()? {
            let Some(namespace) = decode_schema_name(&schema) else {
                continue;
            };
            if namespace == "rag-internal" || namespace.starts_with("rag-internal-") {
                continue;
            }
            session.execute(&format!("SESSION SET SCHEMA {schema}"))?;
            let graphs = session
                .execute("SHOW GRAPHS")?
                .rows()
                .iter()
                .filter_map(|row| row.first()?.as_str().map(str::to_owned))
                .filter(|graph| decode_storage_name("graph", graph).is_some())
                .collect::<Vec<_>>();
            for graph in graphs {
                session.execute(&format!("USE GRAPH {graph}"))?;
                if !session
                    .execute(
                        "MATCH (m:TronGraphMigration) WHERE m.code = 'scope-v2' RETURN m.code",
                    )?
                    .rows()
                    .is_empty()
                {
                    continue;
                }
                for query in [
                    "MATCH (n:TronGraphNode) RETURN n.namespace, n.workspaceCode, n.userCode, n.nodeCode",
                    "MATCH ()-[e:TRON_EDGE]->() RETURN e.namespace, e.workspaceCode, e.userCode, e.edgeCode",
                    "MATCH (n:TronOntologyResource) RETURN n.namespace, n.workspaceCode, n.userCode, n.resourceType, n.resourceCode",
                ] {
                    let mut seen = HashSet::new();
                    for row in session.execute(query)?.rows() {
                        let key = row.iter().map(|v| format!("{v:?}")).collect::<Vec<_>>();
                        if !seen.insert(key) {
                            return Err(grafeo::Error::InvalidValue(format!(
                                "graph scope migration has duplicate identifiers in {schema}/{graph}"
                            )));
                        }
                    }
                }
                pending.push((schema.clone(), graph));
            }
        }
        for (schema, graph) in &pending {
            session.execute(&format!("SESSION SET SCHEMA {schema}"))?;
            session.execute(&format!("USE GRAPH {graph}"))?;
            session.begin_transaction()?;
            let result: Result<(), grafeo::Error> = (|| {
                session.execute("MATCH (n:TronGraphNode) REMOVE n.appCode")?;
                session.execute("MATCH ()-[e:TRON_EDGE]->() REMOVE e.appCode")?;
                session.execute("MATCH (n:TronOntologyResource) REMOVE n.appCode")?;
                session.execute("INSERT (:TronGraphMigration {code: 'scope-v2'})")?;
                session.commit()?;
                Ok(())
            })();
            if result.is_err() {
                let _ = session.rollback();
            }
            result?;
        }
        if !pending.is_empty() {
            self.flush_durable()?;
        }
        Ok(())
    }

    pub(crate) fn session_for_scope(
        &self,
        scope: &ResolvedGraphScope,
    ) -> Result<Session, grafeo::Error> {
        let session = self.database.session();
        self.ensure_scope(&session, scope)?;
        Ok(session)
    }

    pub(crate) fn rag_write_gate(&self) -> Arc<Mutex<()>> {
        self.rag_write_gate.clone()
    }

    pub(crate) fn flush_durable(&self) -> Result<(), grafeo::Error> {
        self.database.wal_checkpoint()
    }

    pub(crate) fn session(&self) -> Session {
        self.database.session()
    }

    pub(crate) fn schema_names(&self) -> Result<Vec<String>, grafeo::Error> {
        let result = self.session().execute("SHOW SCHEMAS")?;
        Ok(result
            .rows()
            .iter()
            .filter_map(|row| {
                row.first()
                    .and_then(|value| value.as_str())
                    .map(str::to_owned)
            })
            .collect())
    }

    fn ensure_scope(
        &self,
        session: &Session,
        scope: &ResolvedGraphScope,
    ) -> Result<(), grafeo::Error> {
        let schema = encode_schema_name(&scope.schema);
        if remember_once(&self.bootstrapped_schemas, &schema) {
            create_if_missing(session, &format!("CREATE SCHEMA {schema} IF NOT EXISTS"))?;
        }

        session.execute(&format!("SESSION SET SCHEMA {schema}"))?;

        let named_graph = encode_graph_name(&scope.named_graph);
        let graph_key = format!("{schema}/{named_graph}");
        let bootstrap_graph = remember_once(&self.bootstrapped_graphs, &graph_key);
        if bootstrap_graph {
            create_if_missing(
                session,
                &format!("CREATE GRAPH {named_graph} IF NOT EXISTS"),
            )?;
        }

        session.execute(&format!("USE GRAPH {named_graph}"))?;
        if bootstrap_graph {
            self.create_indexes(session)?;
        }

        Ok(())
    }

    fn create_indexes(&self, session: &Session) -> Result<(), grafeo::Error> {
        create_index(
            session,
            "CREATE INDEX idx_tron_rag_node_id FOR (n:TronRagNode) ON (n.nodeId)",
        )?;
        create_index(
            session,
            "CREATE INDEX idx_tron_rag_node_generation FOR (n:TronRagNode) ON (n.nodeGeneration)",
        )?;
        create_index(
            session,
            &format!("CREATE INDEX {NODE_CODE_INDEX} FOR (n:{GRAPH_NODE_LABEL}) ON (n.nodeCode)"),
        )?;
        create_index(
            session,
            &format!(
                "CREATE INDEX {NODE_SCOPE_INDEX} FOR (n:{GRAPH_NODE_LABEL}) ON (n.workspaceCode)"
            ),
        )?;
        create_index(
            session,
            &format!(
                "CREATE INDEX {ONTOLOGY_CODE_INDEX} FOR (n:{ONTOLOGY_RESOURCE_LABEL}) ON (n.resourceCode)"
            ),
        )?;
        create_index(
            session,
            &format!(
                "CREATE INDEX {ONTOLOGY_TARGET_INDEX} FOR (n:{ONTOLOGY_RESOURCE_LABEL}) ON (n.targetClassCode)"
            ),
        )?;

        Ok(())
    }
}

fn remember_once(cache: &Mutex<HashSet<String>>, key: &str) -> bool {
    let mut cache = cache.lock().expect("grafeo bootstrap cache mutex poisoned");
    cache.insert(key.to_owned())
}

fn create_index(session: &Session, query: &str) -> Result<(), grafeo::Error> {
    create_if_missing(session, query)
}

fn create_if_missing(session: &Session, query: &str) -> Result<(), grafeo::Error> {
    match session.execute(query) {
        Ok(_) => Ok(()),
        Err(error) if error.to_string().contains("already exists") => Ok(()),
        Err(error) => Err(error),
    }
}

fn open_database(storage_path: &str) -> Result<GrafeoDB, grafeo::Error> {
    if storage_path == ":memory:" {
        return Ok(GrafeoDB::new_in_memory());
    }

    ensure_parent_directory(storage_path)?;
    GrafeoDB::open(storage_path)
}

pub fn encode_schema_name(value: &str) -> String {
    encode_storage_name("ns", value)
}

pub(crate) fn decode_schema_name(value: &str) -> Option<String> {
    decode_storage_name("ns", value)
}

pub fn encode_graph_name(value: &str) -> String {
    encode_storage_name("graph", value)
}

fn encode_storage_name(prefix: &str, value: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";

    let mut encoded = String::from(prefix);
    encoded.push('_');
    for byte in value.as_bytes() {
        encoded.push(HEX[(byte >> 4) as usize] as char);
        encoded.push(HEX[(byte & 0x0f) as usize] as char);
    }
    encoded
}

fn decode_storage_name(prefix: &str, value: &str) -> Option<String> {
    let encoded = value.strip_prefix(&format!("{prefix}_"))?;
    if encoded.len() % 2 != 0 {
        return None;
    }

    let mut bytes = Vec::with_capacity(encoded.len() / 2);
    for index in (0..encoded.len()).step_by(2) {
        let byte = u8::from_str_radix(&encoded[index..index + 2], 16).ok()?;
        bytes.push(byte);
    }

    String::from_utf8(bytes).ok()
}

fn ensure_parent_directory(storage_path: &str) -> Result<(), grafeo::Error> {
    let Some(parent) = Path::new(storage_path).parent() else {
        return Ok(());
    };
    if parent.as_os_str().is_empty() {
        return Ok(());
    }

    fs::create_dir_all(parent)
        .map_err(|error| grafeo::Error::InvalidValue(format!("graph storage path error: {error}")))
}
