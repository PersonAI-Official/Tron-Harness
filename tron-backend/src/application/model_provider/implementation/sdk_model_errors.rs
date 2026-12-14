use eliteforge_agent_core as fw;
use serde_json::Value;

/// Preserve a definite output-budget failure before the protocol parser turns
/// it into a generic abnormal-stop error. Never expose generated arguments.
pub(super) fn output_limit_failure(event: &Value, request: &Value) -> Option<fw::ModelError> {
    if event
        .pointer("/choices/0/finish_reason")
        .and_then(Value::as_str)
        != Some("length")
    {
        return None;
    }
    let limit = request
        .get("max_tokens")
        .and_then(Value::as_u64)
        .map(|limit| limit.to_string())
        .unwrap_or_else(|| "provider default".into());
    Some(fw::ModelError::Fatal(format!(
        "model output token limit reached (finish_reason=length, max_tokens={limit}); increase model maxTokens or modelInvocation.defaultOutputTokens"
    )))
}

/// A gateway's upstream 401 can describe an unavailable model, rather than a
/// rejected Person-AI access token. Keep account recovery scoped to real auth
/// failures so Framework can apply the host-authorized Auto replacement policy.
pub(super) fn classify_upstream_failure(
    mut error: fw::ModelError,
    requested_model: &str,
) -> fw::ModelError {
    let fw::ModelError::Provider(detail) = &mut error else {
        return error;
    };
    let direct_message = detail.message.to_ascii_lowercase();
    let direct_model_error = detail.error_type.as_deref() == Some("invalid_request_error")
        && direct_message.contains("the model does not exist or you do not have access to it");
    if !direct_model_error && detail.error_type.as_deref() != Some("gateway_error") {
        return error;
    }
    // Person-AI answers a plan-restricted upstream vendor with 403
    // `gateway_error` and names the requested model. That model, not the
    // account, is unusable, so Auto may move on to its other authorized
    // candidates. Account-wide 403 (disabled user, no plan at all) does not
    // name the model and must stay terminal.
    let plan_forbidden = detail.http_status == Some(403)
        && detail.error_type.as_deref() == Some("gateway_error")
        && names_requested_model(&direct_message, requested_model);
    let upstream = detail
        .message
        .find('{')
        .and_then(|start| serde_json::from_str::<Value>(&detail.message[start..]).ok());
    let unavailable = direct_model_error
        || plan_forbidden
        || upstream.as_ref().is_some_and(|body| {
            let code = body.pointer("/error/code").and_then(Value::as_str);
            let message = body
                .pointer("/error/message")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_ascii_lowercase();
            matches!(
                code,
                Some("model_not_found" | "model_not_available" | "invalid_model")
            ) || (body.pointer("/error/param").and_then(Value::as_str) == Some("model")
                && (message.contains("does not exist")
                    || message.contains("not found")
                    || message.contains("do not have access")))
        });
    if unavailable {
        detail.category = fw::ProviderErrorCategory::Unavailable;
        detail.error_type = Some("upstream_model_unavailable".into());
        // Keep the gateway's reason when it names the model; it explains which
        // vendor-qualified code the account cannot use.
        if !plan_forbidden {
            detail.message =
                "The selected upstream model does not exist or is not accessible".into();
        }
    }
    error
}

/// Match both the vendor-qualified code sent upstream and its bare model code.
fn names_requested_model(lowercase_message: &str, requested_model: &str) -> bool {
    let requested = requested_model.trim().to_ascii_lowercase();
    if requested.is_empty() {
        return false;
    }
    let bare = requested.rsplit('/').next().unwrap_or(&requested);
    lowercase_message.contains(&requested) || (!bare.is_empty() && lowercase_message.contains(bare))
}
