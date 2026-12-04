use std::collections::{BTreeMap, HashMap};

use grafeo::{Session, Value};
use serde::{Deserialize, Serialize};

use crate::{
    application::graph::{PreparedGraphEdgeWrite, PreparedGraphNodeWrite},
    domain::graph::{GraphEdge, GraphError, GraphNode, GraphPropertyValue, ResolvedGraphScope},
};

const NODE_QUERY: &str = "MATCH (n:TronGraphNode) RETURN \
    n.nodeCode, n.recordLabels, n.businessProps, n.fullText, n.embeddingText, n.semanticPayload, \
    n.createdAt, n.updatedAt, n.namespace, n.workspaceCode, n.userCode";
const EDGE_QUERY: &str = "MATCH (source:TronGraphNode)-[e:TRON_EDGE]->(target:TronGraphNode) RETURN \
    e.edgeCode, e.sourceNodeCode, e.targetNodeCode, e.relationship, e.businessProps, \
    e.fullText, e.embeddingText, e.semanticPayload, e.createdAt, e.updatedAt, e.namespace, e.workspaceCode, \
    e.userCode, source.workspaceCode, target.workspaceCode";

#[derive(Clone)]
pub(super) struct StoredGraphNodeRecord {
    pub node: GraphNode,
    pub semantic_payload: StoredGraphSemanticPayload,
    pub namespace: String,
    pub workspace_code: String,
    pub user_code: String,
}

#[derive(Clone)]
pub(super) struct StoredGraphEdgeRecord {
    pub edge: GraphEdge,
    #[allow(dead_code)]
    pub semantic_payload: StoredGraphSemanticPayload,
    pub namespace: String,
    pub workspace_code: String,
    pub user_code: String,
    pub source_workspace_code: String,
    pub target_workspace_code: String,
}

#[derive(Clone, Debug, Default)]
pub(super) struct StoredGraphSemanticPayload {
    pub model_code: Option<String>,
    pub projection: Option<Vec<f32>>,
    pub slices: Vec<StoredGraphSemanticSlice>,
}

#[derive(Clone, Debug)]
pub(super) struct StoredGraphSemanticSlice {
    #[allow(dead_code)]
    pub chunk_index: usize,
    #[allow(dead_code)]
    pub content: String,
    pub projection: Vec<f32>,
}

#[derive(Debug, Serialize, Deserialize)]
struct StoredGraphSemanticPayloadWire {
    model_code: Option<String>,
    projection: Option<Vec<f32>>,
    slices: Vec<StoredGraphSemanticSliceWire>,
}

#[derive(Debug, Serialize, Deserialize)]
struct StoredGraphSemanticSliceWire {
    chunk_index: usize,
    content: String,
    projection: Vec<f32>,
}

pub(super) trait ScopedRecord {
    fn namespace(&self) -> &str;
    fn workspace_code(&self) -> &str;
    fn user_code(&self) -> &str;
}

impl ScopedRecord for StoredGraphNodeRecord {
    fn namespace(&self) -> &str {
        &self.namespace
    }

    fn workspace_code(&self) -> &str {
        &self.workspace_code
    }

    fn user_code(&self) -> &str {
        &self.user_code
    }
}

impl ScopedRecord for StoredGraphEdgeRecord {
    fn namespace(&self) -> &str {
        &self.namespace
    }

    fn workspace_code(&self) -> &str {
        &self.workspace_code
    }

    fn user_code(&self) -> &str {
        &self.user_code
    }
}

pub(super) fn load_nodes(session: &Session) -> Result<Vec<StoredGraphNodeRecord>, GraphError> {
    let result = session.execute(NODE_QUERY).map_err(storage_error)?;
    result
        .rows()
        .iter()
        .map(|row| parse_node_row(row))
        .collect::<Result<Vec<_>, _>>()
}

pub(super) fn load_edges(session: &Session) -> Result<Vec<StoredGraphEdgeRecord>, GraphError> {
    let result = session.execute(EDGE_QUERY).map_err(storage_error)?;
    result
        .rows()
        .iter()
        .map(|row| parse_edge_row(row))
        .collect::<Result<Vec<_>, _>>()
}

pub(super) fn find_exact_node(
    session: &Session,
    scope: &ResolvedGraphScope,
    node_code: &str,
) -> Result<Option<StoredGraphNodeRecord>, GraphError> {
    Ok(load_nodes(session)?
        .into_iter()
        .find(|record| record.node.node_code == node_code && exact_scope_match(record, scope)))
}

pub(super) fn find_exact_edge(
    session: &Session,
    scope: &ResolvedGraphScope,
    edge_code: &str,
) -> Result<Option<StoredGraphEdgeRecord>, GraphError> {
    Ok(load_edges(session)?
        .into_iter()
        .find(|record| record.edge.edge_code == edge_code && exact_scope_match(record, scope)))
}

pub(super) fn base_scope_params(scope: &ResolvedGraphScope) -> HashMap<String, Value> {
    HashMap::from([
        (
            "namespace".into(),
            Value::from(scope.storage_dimensions.namespace.clone()),
        ),
        (
            "workspaceCode".into(),
            Value::from(scope.storage_dimensions.workspace_code.clone()),
        ),
        (
            "userCode".into(),
            Value::from(scope.storage_dimensions.user_code.clone()),
        ),
    ])
}

pub(super) fn build_node_params(
    scope: &ResolvedGraphScope,
    command: &PreparedGraphNodeWrite,
    created_at: &str,
    updated_at: &str,
) -> HashMap<String, Value> {
    let mut params = base_scope_params(scope);
    params.insert(
        "nodeCode".into(),
        Value::from(command.command.node_code.clone()),
    );
    params.insert(
        "recordLabels".into(),
        Value::List(
            command
                .command
                .labels
                .iter()
                .map(|label| Value::from(label.clone()))
                .collect::<Vec<_>>()
                .into(),
        ),
    );
    params.insert(
        "businessProps".into(),
        graph_properties_to_value(&command.command.properties),
    );
    params.insert(
        "fullText".into(),
        command
            .command
            .full_text
            .clone()
            .map(Value::from)
            .unwrap_or(Value::Null),
    );
    params.insert(
        "embeddingText".into(),
        command
            .command
            .embedding_text
            .clone()
            .map(Value::from)
            .unwrap_or(Value::Null),
    );
    params.insert(
        "semanticPayload".into(),
        semantic_payload_to_value(
            command.semantic_model_code.as_deref(),
            command
                .semantic_projection
                .as_ref()
                .map(|projection| projection.as_slice()),
            &command.semantic_slices,
        ),
    );
    params.insert("createdAt".into(), Value::from(created_at.to_owned()));
    params.insert("updatedAt".into(), Value::from(updated_at.to_owned()));
    params
}

pub(super) fn build_edge_params(
    scope: &ResolvedGraphScope,
    command: &PreparedGraphEdgeWrite,
    source_workspace_code: &str,
    target_workspace_code: &str,
    created_at: &str,
    updated_at: &str,
) -> HashMap<String, Value> {
    let mut params = base_scope_params(scope);
    params.insert(
        "edgeCode".into(),
        Value::from(command.command.edge_code.clone()),
    );
    params.insert(
        "sourceNodeCode".into(),
        Value::from(command.command.source_node_code.clone()),
    );
    params.insert(
        "targetNodeCode".into(),
        Value::from(command.command.target_node_code.clone()),
    );
    params.insert(
        "sourceWorkspaceCode".into(),
        Value::from(source_workspace_code.to_owned()),
    );
    params.insert(
        "targetWorkspaceCode".into(),
        Value::from(target_workspace_code.to_owned()),
    );
    params.insert(
        "relationship".into(),
        Value::from(command.command.relationship.clone()),
    );
    params.insert(
        "businessProps".into(),
        graph_properties_to_value(&command.command.properties),
    );
    params.insert(
        "fullText".into(),
        command
            .command
            .full_text
            .clone()
            .map(Value::from)
            .unwrap_or(Value::Null),
    );
    params.insert(
        "embeddingText".into(),
        command
            .command
            .embedding_text
            .clone()
            .map(Value::from)
            .unwrap_or(Value::Null),
    );
    params.insert(
        "semanticPayload".into(),
        semantic_payload_to_value(
            command.semantic_model_code.as_deref(),
            command
                .semantic_projection
                .as_ref()
                .map(|projection| projection.as_slice()),
            &command.semantic_slices,
        ),
    );
    params.insert("createdAt".into(), Value::from(created_at.to_owned()));
    params.insert("updatedAt".into(), Value::from(updated_at.to_owned()));
    params
}

pub(super) fn exact_scope_match(record: &impl ScopedRecord, scope: &ResolvedGraphScope) -> bool {
    record.namespace() == scope.storage_dimensions.namespace
        && record.workspace_code() == scope.storage_dimensions.workspace_code
        && record.user_code() == scope.storage_dimensions.user_code
}

pub(super) fn visible_scope_match(record: &impl ScopedRecord, scope: &ResolvedGraphScope) -> bool {
    record.namespace() == scope.storage_dimensions.namespace
        && record.user_code() == scope.storage_dimensions.user_code
        && scope
            .visible_workspace_codes
            .contains(&record.workspace_code().to_owned())
}

pub(super) fn storage_error(_error: grafeo::Error) -> GraphError {
    GraphError::StorageFailure
}

pub(super) fn graph_properties_to_value(
    properties: &BTreeMap<String, GraphPropertyValue>,
) -> Value {
    let mut mapped = BTreeMap::new();
    for (key, value) in properties {
        mapped.insert(
            key.clone().into(),
            match value {
                GraphPropertyValue::Text(value) => Value::from(value.clone()),
                GraphPropertyValue::Integer(value) => Value::from(*value),
                GraphPropertyValue::Decimal(value) => Value::from(*value),
                GraphPropertyValue::Boolean(value) => Value::from(*value),
            },
        );
    }

    Value::Map(mapped.into())
}

pub(super) fn graph_properties_from_value(
    value: &Value,
) -> Result<BTreeMap<String, GraphPropertyValue>, GraphError> {
    match value {
        Value::Map(values) => values
            .iter()
            .map(|(key, value)| {
                Ok((
                    key.to_string(),
                    match value {
                        Value::String(text) => GraphPropertyValue::Text(text.to_string()),
                        Value::Int64(number) => GraphPropertyValue::Integer(*number),
                        Value::Float64(number) => GraphPropertyValue::Decimal(*number),
                        Value::Bool(boolean) => GraphPropertyValue::Boolean(*boolean),
                        _ => return Err(GraphError::StorageFailure),
                    },
                ))
            })
            .collect::<Result<BTreeMap<_, _>, _>>(),
        Value::Null => Ok(BTreeMap::new()),
        _ => Err(GraphError::StorageFailure),
    }
}

fn parse_node_row(row: &[Value]) -> Result<StoredGraphNodeRecord, GraphError> {
    Ok(StoredGraphNodeRecord {
        node: GraphNode {
            node_code: required_string(&row[0])?,
            labels: string_list(&row[1])?,
            properties: graph_properties_from_value(&row[2])?,
            full_text: optional_string(&row[3]),
            embedding_text: optional_string(&row[4]),
            created_at: required_string(&row[6])?,
            updated_at: required_string(&row[7])?,
        },
        semantic_payload: semantic_payload_from_value(&row[5])?,
        namespace: required_string(&row[8])?,
        workspace_code: required_string(&row[9])?,
        user_code: required_string(&row[10])?,
    })
}

fn parse_edge_row(row: &[Value]) -> Result<StoredGraphEdgeRecord, GraphError> {
    Ok(StoredGraphEdgeRecord {
        edge: GraphEdge {
            edge_code: required_string(&row[0])?,
            source_node_code: required_string(&row[1])?,
            target_node_code: required_string(&row[2])?,
            relationship: required_string(&row[3])?,
            properties: graph_properties_from_value(&row[4])?,
            full_text: optional_string(&row[5]),
            embedding_text: optional_string(&row[6]),
            created_at: required_string(&row[8])?,
            updated_at: required_string(&row[9])?,
        },
        semantic_payload: semantic_payload_from_value(&row[7])?,
        namespace: required_string(&row[10])?,
        workspace_code: required_string(&row[11])?,
        user_code: required_string(&row[12])?,
        source_workspace_code: required_string(&row[13])?,
        target_workspace_code: required_string(&row[14])?,
    })
}

fn semantic_payload_to_value(
    model_code: Option<&str>,
    projection: Option<&[f32]>,
    slices: &[crate::application::graph::GraphSemanticSlice],
) -> Value {
    if model_code.is_none() && projection.is_none() && slices.is_empty() {
        return Value::Null;
    }

    Value::from(
        serde_json::to_string(&StoredGraphSemanticPayloadWire {
            model_code: model_code.map(str::to_owned),
            projection: projection.map(|projection| projection.to_vec()),
            slices: slices
                .iter()
                .map(|slice| StoredGraphSemanticSliceWire {
                    chunk_index: slice.chunk_index,
                    content: slice.content.clone(),
                    projection: slice.projection.as_slice().to_vec(),
                })
                .collect(),
        })
        .expect("graph semantic payload serialization should succeed"),
    )
}

fn semantic_payload_from_value(value: &Value) -> Result<StoredGraphSemanticPayload, GraphError> {
    match value {
        Value::Null => Ok(StoredGraphSemanticPayload::default()),
        Value::String(text) => {
            let payload = serde_json::from_str::<StoredGraphSemanticPayloadWire>(text)
                .map_err(|_| GraphError::StorageFailure)?;
            Ok(StoredGraphSemanticPayload {
                model_code: payload.model_code,
                projection: payload.projection,
                slices: payload
                    .slices
                    .into_iter()
                    .map(|slice| StoredGraphSemanticSlice {
                        chunk_index: slice.chunk_index,
                        content: slice.content,
                        projection: slice.projection,
                    })
                    .collect(),
            })
        }
        _ => Err(GraphError::StorageFailure),
    }
}

fn required_string(value: &Value) -> Result<String, GraphError> {
    value
        .as_str()
        .map(|value| value.to_owned())
        .ok_or(GraphError::StorageFailure)
}

fn optional_string(value: &Value) -> Option<String> {
    value.as_str().map(|text| text.to_owned())
}

fn string_list(value: &Value) -> Result<Vec<String>, GraphError> {
    match value {
        Value::List(values) => values
            .iter()
            .map(required_string)
            .collect::<Result<Vec<_>, _>>(),
        Value::Null => Ok(Vec::new()),
        _ => Err(GraphError::StorageFailure),
    }
}
