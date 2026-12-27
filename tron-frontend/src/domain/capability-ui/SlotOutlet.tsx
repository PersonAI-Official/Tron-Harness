import type { ComponentType, ReactNode } from "react";

import { CapabilitySlotEntries, type CapabilitySlotEntriesProps } from "./CapabilitySlotEntries";
import { CapabilityToolCardSlot } from "./CapabilityToolCardSlot";
import {
  SLOT_POLICIES,
  type CapabilitySlotOutletWrapper,
} from "./slotRegistry";

export interface SlotOutletProps extends CapabilitySlotEntriesProps {
  /** Fallback view for `chat.tool-card` (default: raw JSON view). */
  fallback?: ReactNode;
  /** Stable per-instance key (tool call id / message id) for local outlet state. */
  slotKey?: string;
}

/**
 * Dedicated outlet wrappers referenced by `SLOT_POLICIES[slot].wrapper`.
 * Adding a wrapper is one entry here plus its policy `wrapper` value.
 */
const SLOT_WRAPPERS: Record<CapabilitySlotOutletWrapper, ComponentType<SlotOutletProps>> = {
  "tool-card": CapabilityToolCardSlot,
};

/**
 * Host mount point for a capability slot. Resolves the slot's `SLOT_POLICIES`
 * entry: a slot with a dedicated wrapper renders through `SLOT_WRAPPERS`
 * (e.g. `CapabilityToolCardSlot` for `chat.tool-card`), otherwise the generic
 * `CapabilitySlotEntries` body applies the policy's filtering, chain matcher
 * and combination mode and wraps every entry in an error boundary.
 */
export function SlotOutlet({ fallback, slotKey, ...props }: SlotOutletProps): ReactNode {
  const wrapper = SLOT_POLICIES[props.name].wrapper;
  if (wrapper) {
    const Wrapper = SLOT_WRAPPERS[wrapper];
    return <Wrapper {...props} fallback={fallback} slotKey={slotKey} />;
  }
  return <CapabilitySlotEntries {...props} />;
}

export default SlotOutlet;
