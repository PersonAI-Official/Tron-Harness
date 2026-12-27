import { useMemo, type ReactNode } from "react";

import { CapabilityErrorBoundary } from "./CapabilityErrorBoundary";
import { useCapabilityEnvironment } from "./capabilityEnvironment";
import {
  resolveCapabilitySlotEntries,
  useCapabilitySlotEntries,
} from "./slotRegistry";
import type {
  CapabilitySlotEntry,
  CapabilitySlotMode,
  CapabilitySlotName,
  CapabilitySlotProps,
  CapabilitySurfaceDescriptor,
  CapabilityToolResult,
  RouteInfo,
} from "./types";

export interface CapabilitySlotEntriesProps {
  name: CapabilitySlotName;
  /** Restrict to one pack (used by page / tab / widget hosts). */
  packId?: string;
  /** Restrict to one surface id (used by page / tab / widget hosts). */
  surfaceId?: string;
  /** Optional wrapper class; when omitted entries render as a fragment. */
  className?: string;
  /** Current right-panel scope (`global` | `chat` | `topic` | `task`). */
  scope?: string;
  /** Whether the hosting page/tab is currently active. */
  active?: boolean;
  route?: RouteInfo;
  /** ChatMessage for `chat.message.action`. */
  message?: unknown;
  /** Which message action placement to render (`actions` default, or `addon`). */
  placement?: "actions" | "addon";
  /** Tool result for `chat.tool-card`. */
  toolResult?: CapabilityToolResult;
  /** Tool name to match for `chat.tool-card` (default: `toolResult.toolName`). */
  matchTool?: string;
  /** Override the slot's combination mode. */
  mode?: CapabilitySlotMode;
}

function entrySurface(entry: CapabilitySlotEntry): CapabilitySurfaceDescriptor {
  if (entry.descriptor) return entry.descriptor;
  return {
    id: entry.surfaceId,
    slot: entry.slot,
    title: entry.title ?? {},
    ...(entry.order !== undefined ? { order: entry.order } : {}),
    ...(entry.icon !== undefined ? { icon: entry.icon } : {}),
    ...(entry.matchTools !== undefined ? { matchTools: entry.matchTools } : {}),
    ...(entry.messageRoles !== undefined ? { messageRoles: entry.messageRoles } : {}),
    ...(entry.scopes !== undefined ? { scopes: entry.scopes } : {}),
    ...(entry.placement !== undefined ? { placement: entry.placement } : {}),
  };
}

/**
 * Generic body of a capability slot: resolves registrations through the
 * slot's `SLOT_POLICIES` entry, sorts them, wraps every entry in its own
 * `CapabilityErrorBoundary` and renders the result. Slot-specific chrome (for
 * example the `chat.tool-card` raw-JSON toggle) belongs in a dedicated wrapper
 * such as `CapabilityToolCardSlot`, not here.
 */
export function CapabilitySlotEntries({
  name,
  packId,
  surfaceId,
  className,
  scope,
  active,
  route,
  message,
  placement,
  toolResult,
  matchTool,
  mode,
}: CapabilitySlotEntriesProps): ReactNode {
  const entries = useCapabilitySlotEntries();
  const { locale, appearance, workspaceCode } = useCapabilityEnvironment();

  const resolved = useMemo(
    () => resolveCapabilitySlotEntries(entries, {
      name,
      packId,
      surfaceId,
      scope,
      message,
      placement,
      toolResult,
      matchTool,
      mode,
    }),
    [entries, name, packId, surfaceId, scope, message, placement, toolResult, matchTool, mode],
  );

  if (resolved.length === 0) return null;

  const content = resolved.map((entry) => {
    const Component = entry.component;
    const props: CapabilitySlotProps = {
      ctx: entry.ctx,
      surface: entrySurface(entry),
      locale,
      appearance,
      workspaceCode,
      active,
      scope,
      route,
      message,
      toolResult,
    };
    return (
      <CapabilityErrorBoundary
        key={`${entry.packId}/${entry.surfaceId}/${entry.sequence}`}
        packId={entry.packId}
        surfaceId={entry.surfaceId}
        resetKey={entry.sequence}
      >
        <Component {...props} />
      </CapabilityErrorBoundary>
    );
  });

  if (className !== undefined) {
    return (
      <div data-capability-slot={name} className={className}>
        {content}
      </div>
    );
  }
  return <>{content}</>;
}
