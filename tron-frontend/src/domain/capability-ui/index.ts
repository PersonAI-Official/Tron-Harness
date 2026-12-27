/**
 * Tron native capability UI kernel — public host integration surface.
 *
 * Host wiring only needs:
 *  - `useCapabilityUiLoader()` once in the authenticated shell
 *  - `useCapabilityCatalog()` / `useCapabilityPackSurfaces()` / hooks for menus
 *  - `<SlotOutlet>` at the 11 host slot mount points
 *  - `<CapabilityIframePage>` for `mode: "iframe"` page surfaces
 *  - `getCapabilityPageContext()` merged into the assistant page context
 *  - `<SurfacePermissionConsentDialog />` once (store-driven, auto fallback)
 *  - `registerCapabilityNavigator(navigate)` so plugin navigation uses the router
 */

export {
  CAPABILITY_SLOT_NAMES,
  isCapabilitySlotName,
} from "./types";
export type {
  CapabilityApiInit,
  CapabilityAppearance,
  CapabilityConfirmRequest,
  CapabilityConsentRequest,
  CapabilityIframeBundle,
  CapabilityIframeContext,
  CapabilityPackAgentInfo,
  CapabilityPackEvent,
  CapabilityPackPermissions,
  CapabilityPageContext,
  CapabilityPortableError,
  CapabilitySlotComponent,
  CapabilitySlotEntry,
  CapabilitySlotMode,
  CapabilitySlotName,
  CapabilitySlotProps,
  CapabilitySurfaceCatalog,
  CapabilitySurfaceDescriptor,
  CapabilitySurfaceMode,
  CapabilitySurfacePack,
  CapabilityToolResult,
  CapabilityUiConfirmOptions,
  CapabilityUiContext,
  CapabilityUiToastOptions,
  CapabilityUiToastTone,
  FloatingPanelFrameProps,
  RouteInfo,
} from "./types";

export {
  installTronUiRuntime,
  getTronUiRuntime,
  tronUiRuntime,
} from "./runtimeHost";
export type { TronUiRuntime } from "./runtimeHost";

export {
  CAPABILITY_SLOT_MODES,
  SLOT_POLICIES,
  SlotRegistry,
  slotRegistry,
  useCapabilitySlotEntries,
  getCapabilitySlotEntries,
  capabilityToolMatchNames,
  capabilitySurfaceMatchesScope,
  sortCapabilitySlotEntries,
  resolveCapabilitySlotEntries,
} from "./slotRegistry";
export type {
  CapabilitySlotChainMatcher,
  CapabilitySlotOutletWrapper,
  CapabilitySlotQuery,
  CapabilitySlotResolutionPolicy,
} from "./slotRegistry";

export { SlotOutlet } from "./SlotOutlet";
export type { SlotOutletProps } from "./SlotOutlet";

export { CapabilityToolCardSlot } from "./CapabilityToolCardSlot";
export type { CapabilityToolCardSlotProps } from "./CapabilityToolCardSlot";

export { CapabilityErrorBoundary } from "./CapabilityErrorBoundary";
export type { CapabilityErrorBoundaryProps } from "./CapabilityErrorBoundary";

export { FloatingPanelFrame } from "./FloatingPanelFrame";

export {
  CapabilityIframePage,
} from "./CapabilityIframePage";
export type { CapabilityIframePageProps } from "./CapabilityIframePage";

export {
  buildCapabilityIframeDocument,
  buildIframeDocument,
} from "./iframeDocument";
export type { CapabilityIframeDocument } from "./iframeDocument";

export {
  CAPABILITY_ROUTE_RULES,
  capabilityRoutePermission,
  evaluateCapabilityRoute,
  normalizeCapabilityApiPath,
  createCapabilityApi,
  createCapabilityBridge,
  createCapabilityContextApi,
  createCapabilityUi,
  serializeCapabilityError,
  CapabilityApiError,
  CapabilityPermissionDeniedError,
} from "./bridgeProxy";
export type {
  CapabilityApiErrorOptions,
  CapabilityBridge,
  CapabilityRouteAccess,
  CapabilityRouteDecision,
  CapabilityRouteMatcher,
  CapabilityRoutePermission,
  CapabilityRouteRule,
  CapabilityToastOptions,
} from "./bridgeProxy";

export {
  getCapabilityCatalogSnapshot,
  getCapabilityCatalogState,
  getCapabilitySurfacePack,
  subscribeCapabilityCatalog,
  refreshCapabilityCatalog,
  registerCapabilityCatalogRefresh,
  updateCapabilityPackGrants,
  useCapabilityCatalog,
  useCapabilityPackSurfaces,
  useCapabilityUiReady,
  useCapabilityRuntimeVersion,
  useCapabilitySettingsPages,
} from "./capabilityUiStore";
export type {
  CapabilityCatalogState,
  CapabilitySettingsPageItem,
} from "./capabilityUiStore";

export {
  getCapabilityPageContext,
  getCapabilityPageContextForPack,
  setCapabilityPageContext,
  clearCapabilityPageContext,
  resetCapabilityPageContexts,
  subscribeCapabilityPageContext,
  useCapabilityPageContext,
} from "./capabilityPageContext";

export {
  registerCapabilityNavigator,
  navigateCapability,
} from "./navigationBridge";

export {
  CAPABILITY_INSERT_DRAFT_EVENT,
  CAPABILITY_ATTACH_CONTEXT_EVENT,
  OPEN_MAIN_ASSISTANT_EVENT,
  openCapabilitySession,
  openCapabilityAssistant,
  insertCapabilityDraft,
  attachCapabilityContext,
  createCapabilityChat,
} from "./chatBridge";
export type {
  CapabilityAttachContextDetail,
  CapabilityInsertDraftDetail,
  CapabilityOpenAssistantDetail,
} from "./chatBridge";

export {
  getCapabilityPermissionLabel,
  isConsentGatedPermission,
  useCapabilityConsentRequest,
  useCapabilityConfirmRequest,
  requestCapabilityPermission,
  requestCapabilityConfirm,
  resolveCapabilityPermission,
  resolveCapabilityConfirm,
  registerCapabilityDialogHost,
  useCapabilityDialogActive,
  ensureCapabilityDialogMounted,
  cancelAllCapabilityDialogs,
} from "./permissionConsent";

export {
  SurfacePermissionConsentDialog,
} from "./SurfacePermissionConsentDialog";
export type {
  SurfacePermissionConsentDialogProps,
} from "./SurfacePermissionConsentDialog";

export {
  CapabilityUiLoader,
  capabilityUiLoader,
  useCapabilityUiLoader,
} from "./pluginLoader";
export type { CapabilityPluginModule } from "./pluginLoader";

export {
  startCapabilityPackEventStream,
} from "./packEvents";

export {
  readCapabilityAppearance,
  getCapabilityWorkspaceCode,
  useCapabilityEnvironment,
} from "./capabilityEnvironment";
export type { CapabilityEnvironment } from "./capabilityEnvironment";
