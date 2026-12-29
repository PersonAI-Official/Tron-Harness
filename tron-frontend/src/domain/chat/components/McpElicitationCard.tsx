import { useMemo } from "react";
import { useTranslation } from "react-i18next";
import {
  type McpElicitationAction,
  type McpElicitationField,
  type McpElicitationFieldError,
  type McpElicitationLabels,
} from "@personai/agent-ui-chat-core";
import { McpElicitationCard as SharedMcpElicitationCard } from "@personai/agent-ui-chat-react";
import { useToast } from "@/components/ui/toast";
import { respondMcpElicitation } from "@/domain/chat/api/mcpInteractionApi";
import type { McpElicitationInteraction } from "@/domain/chat/model/mcpInteraction";
import { isApiError } from "@/shared/api/httpClient";
import { openExternalUrlInSystemBrowser } from "@/shared/desktop/openExternalUrl";

export interface McpElicitationCardProps {
  request: McpElicitationInteraction;
  /** Called after the backend accepted (or terminally closed) the answer. */
  onResolved: () => void;
}

const TERMINAL_ELICITATION_ERROR_CODES = new Set([
  "MCP_ELICITATION_NOT_FOUND",
  "MCP_ELICITATION_EXPIRED",
  "MCP_ELICITATION_CANCELLED",
  "MCP_ELICITATION_ALREADY_ANSWERED",
]);

function isTerminalElicitationError(reason: unknown): boolean {
  if (!isApiError(reason)) return false;
  if (reason.status === 404 || reason.status === 409 || reason.status === 410) {
    return true;
  }
  return Boolean(
    reason.code && TERMINAL_ELICITATION_ERROR_CODES.has(reason.code),
  );
}

/**
 * Thin Tron host wrapper around `@personai/agent-ui-chat-react`'s
 * `McpElicitationCard`. Owns i18n labels, API submission, terminal error
 * handling, toasts, and opening external URLs in the system browser.
 */
export function McpElicitationCard({
  request,
  onResolved,
}: McpElicitationCardProps) {
  const { t } = useTranslation("pages");
  const toast = useToast();

  const labels = useMemo<McpElicitationLabels>(() => {
    const fieldError = (
      field: McpElicitationField,
      code: McpElicitationFieldError,
    ) => {
      switch (code) {
        case "required":
          return t(
            "chat.mcpElicitation.errors.required",
            "This field is required.",
          );
        case "number":
          return t("chat.mcpElicitation.errors.number", "Enter a number.");
        case "integer":
          return t(
            "chat.mcpElicitation.errors.integer",
            "Enter a whole number.",
          );
        case "minLength":
          return t(
            "chat.mcpElicitation.errors.minLength",
            "Must be at least {{min}} characters.",
            { min: field.minLength ?? 0 },
          );
        case "maxLength":
          return t(
            "chat.mcpElicitation.errors.maxLength",
            "Must be at most {{max}} characters.",
            { max: field.maxLength ?? 0 },
          );
        case "minimum":
          return t(
            "chat.mcpElicitation.errors.minimum",
            "Must be at least {{min}}.",
            { min: field.minimum ?? 0 },
          );
        case "maximum":
          return t(
            "chat.mcpElicitation.errors.maximum",
            "Must be at most {{max}}.",
            { max: field.maximum ?? 0 },
          );
        case "pattern":
        case "format":
          return t(
            "chat.mcpElicitation.errors.pattern",
            "The value does not match the required format.",
          );
        case "enum":
        default:
          return t("chat.mcpElicitation.errors.invalid", "Invalid value.");
      }
    };

    return {
      ariaLabel: t("chat.mcpElicitation.ariaLabel", "Approve MCP operation"),
      title: t("chat.mcpElicitation.title", "Approve MCP operation"),
      source: (server) =>
        t("chat.mcpElicitation.source", "From MCP server {{server}}", {
          server,
        }),
      tool: (toolName) =>
        t("chat.mcpElicitation.tool", "Tool: {{tool}}", { tool: toolName }),
      targetOrigin: t("chat.mcpElicitation.targetOrigin", "Target origin"),
      originUnavailable: t(
        "chat.mcpElicitation.originUnavailable",
        "No valid HTTPS origin",
      ),
      invalidUrl: t(
        "chat.mcpElicitation.invalidUrl",
        "This URL is not a valid HTTPS address and cannot be confirmed.",
      ),
      openUrl: t("chat.mcpElicitation.openUrl", "Open in browser"),
      openingUrl: t("chat.mcpElicitation.openingUrl", "Opening..."),
      popupBlocked: t(
        "chat.mcpElicitation.popupBlocked",
        "The authorization page could not be opened. Allow popups and try again.",
      ),
      booleanHint: t("chat.mcpElicitation.booleanHint", "Toggle to confirm"),
      selectPlaceholder: t(
        "chat.mcpElicitation.selectPlaceholder",
        "Select an option",
      ),
      noFields: t(
        "chat.mcpElicitation.noFields",
        "This confirmation has no additional fields. Confirm to continue or decline the operation.",
      ),
      unsupported: (fields) =>
        t(
          "chat.mcpElicitation.unsupported",
          "Some fields are not supported by this form and are left to the MCP server: {{fields}}",
          { fields: fields.join(", ") },
        ),
      cancel: t("chat.mcpElicitation.cancel", "Cancel"),
      decline: t("chat.mcpElicitation.decline", "Decline"),
      confirm: t("chat.mcpElicitation.confirm", "Confirm and submit"),
      complete: t("chat.mcpElicitation.complete", "I have completed it"),
      submitting: t("chat.mcpElicitation.submitting", "Submitting..."),
      submitFailed: t(
        "chat.mcpElicitation.failed",
        "The MCP response could not be sent.",
      ),
      fieldError,
    };
  }, [t]);

  function handleOpenUrl(url: string): Promise<boolean> {
    return openExternalUrlInSystemBrowser(url);
  }

  async function handleSubmit(
    action: McpElicitationAction,
    content?: Record<string, unknown>,
  ): Promise<void> {
    try {
      const response = await respondMcpElicitation(
        request.sessionCode,
        request.id,
        {
          action,
          ...(content ? { content } : {}),
        },
      );
      if (action === "accept" && !response.accepted) {
        throw new Error(
          t(
            "chat.mcpElicitation.rejected",
            "The MCP server rejected this response.",
          ),
        );
      }
      toast.success(
        action === "accept"
          ? t(
              "chat.mcpElicitation.submitted",
              "Response sent to the MCP server",
            )
          : action === "decline"
            ? t("chat.mcpElicitation.declinedToast", "Operation declined")
            : t("chat.mcpElicitation.cancelledToast", "Operation cancelled"),
      );
      onResolved();
    } catch (reason) {
      const message =
        reason instanceof Error && reason.message
          ? reason.message
          : t(
              "chat.mcpElicitation.failed",
              "The MCP response could not be sent.",
            );
      if (isTerminalElicitationError(reason)) {
        toast.warning(message);
        onResolved();
        return;
      }
      toast.error(message);
      throw new Error(message);
    }
  }

  return (
    <SharedMcpElicitationCard
      request={request}
      labels={labels}
      onOpenUrl={handleOpenUrl}
      onSubmit={handleSubmit}
    />
  );
}
