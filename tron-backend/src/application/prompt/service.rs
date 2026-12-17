use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::{Arc, Mutex},
};

use serde_json::Value;

use crate::{
    application::{
        prompt::PromptRepository, variable::VariableService,
    },
    domain::prompt::{
        Prompt, PromptRuntimeProvider, PromptVariable, PromptVariableSourceKind,
        PromptVariableType, render_typed_template,
    },
    shared::{
        id::{IdGenerator, SnowflakeId},
        time::current_timestamp,
    },
};

mod platform;
mod template;
mod validation;

const RETIRED_BUILTIN_PROMPT_CATALOG_KEYS: &[&str] = &[
    "agent.final-output",
    "agent.role.main",
    "agent.role.explorer",
    "agent.role.project-manager",
    "agent.role.product-manager",
    "agent.role.full-stack-developer",
    "agent.role.tester",
    "agent.steer-continuity",
    "memory.session-summary-system",
    "memory.compaction-system",
    "memory.goal-judge-system",
    "memory.goal-judge-retry-system",
    "rag.tree-summary",
    "terminal.chat-system",
    "terminal.explain-system",
    "terminal.command-generate-system",
];
const RETIRED_BUILTIN_PROMPT_CODES: &[&str] = &[
    "SYS_AGENT_FINAL_OUTPUT",
    "ROLE_MAIN_AGENT",
    "ROLE_EXPLORER",
    "ROLE_PROJECT_MANAGER",
    "ROLE_PRODUCT_MANAGER",
    "ROLE_FULL_STACK_DEVELOPER",
    "ROLE_TESTER",
    "SYS_AGENT_STEER_CONTINUITY",
    "SYS_MEMORY_SESSION_SUMMARY",
    "SYS_MEMORY_COMPACTION",
    "SYS_MEMORY_GOAL_JUDGE",
    "SYS_MEMORY_GOAL_JUDGE_RETRY",
    "SYS_RAG_TREE_SUMMARY",
    "SYS_TERMINAL_CHAT",
    "SYS_TERMINAL_EXPLAIN",
    "SYS_TERMINAL_COMMAND_GENERATE",
];

#[derive(Clone)]
pub struct PromptService {
    repository: Arc<Mutex<Box<dyn PromptRepository>>>,
    variables: VariableService,
    ids: Arc<dyn IdGenerator>,
}

impl PromptService {
    pub fn new(
        repository: impl PromptRepository + 'static,
        variables: VariableService,
        ids: Arc<dyn IdGenerator>,
    ) -> Self {
        Self {
            repository: Arc::new(Mutex::new(Box::new(repository))),
            variables,
            ids,
        }
    }

    fn all_prompts(&self) -> Result<Vec<Prompt>, crate::domain::prompt::PromptError> {
        self.repository
            .lock()
            .expect("prompt repository mutex poisoned")
            .list_prompts()
    }

    pub fn bootstrap_builtins(&self) -> Result<(), crate::domain::prompt::PromptError> {
        let existing = self.all_prompts()?;
        for definition in crate::domain::prompt::builtin_prompts() {
            if let Some(current) = existing.iter().find(|prompt| {
                prompt.catalog_key.as_deref() == Some(definition.catalog_key.as_str())
                    || prompt.prompt_code == definition.prompt_code
            }) {
                if current.built_in
                    && (current.version < definition.version
                        || current.category != definition.category)
                {
                    let mut prompt = current.clone();
                    let now = current_timestamp();
                    prompt.category = definition.category;
                    if current.version < definition.version {
                        prompt.display_name = definition.display_name.clone();
                        prompt.prompt_body = definition.prompt_body.clone();
                        prompt.description = Some(definition.description.clone());
                        prompt.version = definition.version;
                        prompt.variables = crate::domain::prompt::builtin_prompt_variables(
                            &definition.catalog_key,
                        )
                        .expect("builtin prompt definition must produce its variable contracts");
                    } else {
                        // A locally edited built-in keeps its text when only
                        // its catalog category changes.
                        prompt.version = prompt
                            .version
                            .checked_add(1)
                            .ok_or(crate::domain::prompt::PromptError::StorageFailure)?;
                    }
                    prompt.updated_at = now;
                    self.repository
                        .lock()
                        .expect("prompt repository mutex poisoned")
                        .update_prompt(&prompt, current.version)?;
                }
                continue;
            }
            let now = current_timestamp();
            let prompt = Prompt {
                id: SnowflakeId::new(
                    self.ids
                        .next_id()
                        .map_err(|_| crate::domain::prompt::PromptError::StorageFailure)?
                        .value(),
                ),
                prompt_code: definition.prompt_code.clone(),
                display_name: definition.display_name.clone(),
                category: definition.category,
                prompt_body: definition.prompt_body.clone(),
                description: Some(definition.description.clone()),
                enabled: true,
                version: definition.version,
                variables: crate::domain::prompt::builtin_prompt_variables(&definition.catalog_key)
                    .expect("builtin prompt definition must produce its variable contracts"),
                built_in: true,
                runtime_required: definition.runtime_required,
                catalog_key: Some(definition.catalog_key.clone()),
                created_at: now.clone(),
                updated_at: now,
            };
            self.repository
                .lock()
                .expect("prompt repository mutex poisoned")
                .create_prompt(&prompt)?;
        }
        Ok(())
    }

    pub fn retire_removed_builtins(&self) -> Result<(), crate::domain::prompt::PromptError> {
        let retired_prompt_codes = self
            .all_prompts()?
            .into_iter()
            .filter(|prompt| {
                prompt
                    .catalog_key
                    .as_deref()
                    .is_some_and(|key| RETIRED_BUILTIN_PROMPT_CATALOG_KEYS.contains(&key))
                    || RETIRED_BUILTIN_PROMPT_CODES.contains(&prompt.prompt_code.as_str())
            })
            .map(|prompt| prompt.prompt_code)
            .collect::<Vec<_>>();
        let mut repository = self
            .repository
            .lock()
            .expect("prompt repository mutex poisoned");
        for prompt_code in retired_prompt_codes {
            repository.delete_prompt(&prompt_code)?;
        }
        Ok(())
    }

    pub fn runtime_prompt_text(
        &self,
        catalog_key: &str,
        runtime_values: &HashMap<PromptRuntimeProvider, Value>,
    ) -> Result<Option<String>, crate::domain::prompt::PromptError> {
        let records = self.all_prompts()?;
        self.runtime_prompt_text_from_records(&records, catalog_key, runtime_values)
    }

    pub fn runtime_prompt_texts(
        &self,
        catalog_keys: &[&str],
        runtime_values: &HashMap<PromptRuntimeProvider, Value>,
    ) -> Result<std::collections::BTreeMap<String, String>, crate::domain::prompt::PromptError>
    {
        let records = self.all_prompts()?;
        let mut resolved = std::collections::BTreeMap::new();
        for key in catalog_keys {
            if let Some(text) =
                self.runtime_prompt_text_from_records(&records, key, runtime_values)?
            {
                resolved.insert((*key).to_owned(), text);
            }
        }
        Ok(resolved)
    }

    fn runtime_prompt_text_from_records(
        &self,
        records: &[Prompt],
        catalog_key: &str,
        runtime_values: &HashMap<PromptRuntimeProvider, Value>,
    ) -> Result<Option<String>, crate::domain::prompt::PromptError> {
        let prompt = records
            .iter()
            .find(|record| record.catalog_key.as_deref() == Some(catalog_key));
        let (prompt_body, variables) = match prompt {
            Some(prompt) => {
                if !prompt.enabled {
                    return Ok(None);
                }
                let prompt_body = prompt.prompt_body.clone();
                (prompt_body, prompt.variables.clone())
            }
            None => {
                let definition = crate::domain::prompt::builtin_prompt(catalog_key)
                    .ok_or(crate::domain::prompt::PromptError::NotFound)?;
                let prompt_body = definition.prompt_body.clone();
                let variables = crate::domain::prompt::builtin_prompt_variables(catalog_key)
                    .ok_or(crate::domain::prompt::PromptError::NotFound)?;
                (prompt_body, variables)
            }
        };
        Ok(Some(self.render_prompt_body(
            &variables,
            &prompt_body,
            runtime_values,
        )?))
    }

    fn render_prompt_body(
        &self,
        variables: &[PromptVariable],
        prompt_body: &str,
        runtime_values: &HashMap<PromptRuntimeProvider, Value>,
    ) -> Result<String, crate::domain::prompt::PromptError> {
        let keys = managed_variable_keys(variables);
        let managed_values = if keys.is_empty() {
            BTreeMap::new()
        } else {
            self.variables
                .resolve_platform_prompt_variable_values(&keys)
                .map_err(managed_variable_validation_error)?
        };
        let mut typed_values = HashMap::with_capacity(variables.len());
        for variable in variables {
            let value = match variable.source_kind {
                PromptVariableSourceKind::Managed => {
                    let key = variable
                        .managed_variable_key
                        .as_deref()
                        .expect("managed variables are normalized before rendering");
                    let value = managed_values.get(key).ok_or_else(|| {
                        crate::domain::prompt::PromptError::InvalidInput(format!(
                            "managed variable must be an existing platform-scope, non-sensitive variable with a value: {key}"
                        ))
                    })?;
                    managed_variable_value(&variable.name, variable.variable_type, value)?
                }
                PromptVariableSourceKind::Runtime => {
                    let provider = variable
                        .runtime_provider
                        .expect("runtime variables are normalized before rendering");
                    runtime_values.get(&provider).cloned().ok_or_else(|| {
                        crate::domain::prompt::PromptError::InvalidInput(format!(
                            "runtime variable is unavailable: {}",
                            variable.name
                        ))
                    })?
                }
            };
            typed_values.insert(variable.name.clone(), value);
        }
        render_typed_template(prompt_body, variables, &typed_values).map_err(Into::into)
    }

    fn validate_platform_managed_variables(
        &self,
        variables: &[PromptVariable],
    ) -> Result<(), crate::domain::prompt::PromptError> {
        let options = self
            .variables
            .list_platform_prompt_variable_options(crate::domain::variable::VariableCatalogQuery {
                search: None,
            })
            .map_err(managed_variable_validation_error)?;
        let values = self
            .variables
            .resolve_platform_prompt_variable_values(&managed_variable_keys(variables))
            .map_err(managed_variable_validation_error)?;
        validate_managed_variables(
            variables,
            options.iter().map(|option| option.key.as_str()),
            &values,
        )
    }
}

fn managed_variable_keys(variables: &[PromptVariable]) -> BTreeSet<String> {
    variables
        .iter()
        .filter(|variable| variable.source_kind == PromptVariableSourceKind::Managed)
        .filter_map(|variable| variable.managed_variable_key.clone())
        .collect()
}

fn validate_managed_variables<'a>(
    variables: &[PromptVariable],
    available_keys: impl Iterator<Item = &'a str>,
    values: &BTreeMap<String, String>,
) -> Result<(), crate::domain::prompt::PromptError> {
    let available_keys = available_keys.collect::<BTreeSet<_>>();
    for variable in variables
        .iter()
        .filter(|variable| variable.source_kind == PromptVariableSourceKind::Managed)
    {
        let key = variable
            .managed_variable_key
            .as_deref()
            .expect("managed variables are normalized before validation");
        if !available_keys.contains(key) {
            return Err(crate::domain::prompt::PromptError::InvalidInput(format!(
                "managed variable must be an existing platform-scope, non-sensitive variable with a value: {key}"
            )));
        }
        let value = values.get(key).ok_or_else(|| {
            crate::domain::prompt::PromptError::InvalidInput(format!(
                "managed variable must be an existing platform-scope, non-sensitive variable with a value: {key}"
            ))
        })?;
        validate_managed_variable_type(&variable.name, variable.variable_type, value)?;
    }
    Ok(())
}

fn validate_managed_variable_type(
    placeholder_name: &str,
    variable_type: PromptVariableType,
    value: &str,
) -> Result<(), crate::domain::prompt::PromptError> {
    managed_variable_value(placeholder_name, variable_type, value).map(|_| ())
}

fn managed_variable_value(
    placeholder_name: &str,
    variable_type: PromptVariableType,
    value: &str,
) -> Result<Value, crate::domain::prompt::PromptError> {
    if variable_type == PromptVariableType::String {
        return Ok(Value::String(value.to_string()));
    }
    let parsed = serde_json::from_str::<Value>(value).map_err(|_| {
        crate::domain::prompt::PromptError::InvalidInput(format!(
            "managed variable value does not match {}: {placeholder_name}",
            variable_type.code()
        ))
    })?;
    let matches_type = match variable_type {
        PromptVariableType::String => true,
        PromptVariableType::Number => parsed.is_number(),
        PromptVariableType::Boolean => parsed.is_boolean(),
        PromptVariableType::Json => parsed.is_object() || parsed.is_array(),
    };
    matches_type.then_some(parsed).ok_or_else(|| {
        crate::domain::prompt::PromptError::InvalidInput(format!(
            "managed variable value does not match {}: {placeholder_name}",
            variable_type.code()
        ))
    })
}

fn managed_variable_validation_error(
    _: crate::domain::variable::VariableError,
) -> crate::domain::prompt::PromptError {
    crate::domain::prompt::PromptError::InvalidInput(
        "managed variable must be an existing platform-scope, non-sensitive variable with a value"
            .into(),
    )
}
