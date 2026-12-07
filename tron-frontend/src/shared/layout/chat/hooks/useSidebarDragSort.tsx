import {
  createContext,
  useCallback,
  useContext,
  useMemo,
  useState,
  type DragEvent,
  type ReactNode,
} from "react";
import { computeReorderedIds } from "@/shared/lib/reorderSlots";

type DropEdge = "before" | "after";

interface DragState {
  scope: string;
  id: string;
}

interface DropTargetState {
  scope: string;
  id: string;
  edge: DropEdge;
}

interface SidebarDragContextValue {
  activeDrag: DragState | null;
  dropTarget: DropTargetState | null;
  startDrag: (scope: string, id: string) => void;
  updateDropTarget: (next: DropTargetState | null) => void;
  endDrag: () => void;
}

const SIDEBAR_DRAG_MIME = "application/x-tron-sidebar-drag";

const SidebarDragContext = createContext<SidebarDragContextValue | null>(null);

export function SidebarDragProvider({ children }: { children: ReactNode }) {
  const [activeDrag, setActiveDrag] = useState<DragState | null>(null);
  const [dropTarget, setDropTarget] = useState<DropTargetState | null>(null);

  const startDrag = useCallback((scope: string, id: string) => {
    setActiveDrag({ scope, id });
    setDropTarget(null);
  }, []);

  const updateDropTarget = useCallback((next: DropTargetState | null) => {
    setDropTarget((current) => {
      if (
        current?.scope === next?.scope &&
        current?.id === next?.id &&
        current?.edge === next?.edge
      ) {
        return current;
      }
      return next;
    });
  }, []);

  const endDrag = useCallback(() => {
    setActiveDrag(null);
    setDropTarget(null);
  }, []);

  const value = useMemo(
    () => ({ activeDrag, dropTarget, startDrag, updateDropTarget, endDrag }),
    [activeDrag, dropTarget, startDrag, updateDropTarget, endDrag],
  );

  return (
    <SidebarDragContext.Provider value={value}>
      {children}
    </SidebarDragContext.Provider>
  );
}

export function SidebarDropIndicator({ edge }: { edge: DropEdge | null }) {
  if (!edge) return null;
  return (
    <span
      aria-hidden="true"
      className={`pointer-events-none absolute inset-x-1.5 z-20 flex items-center ${edge === "before" ? "top-0 -translate-y-1/2" : "bottom-0 translate-y-1/2"}`}
    >
      <span className="size-1.5 shrink-0 rounded-full bg-primary" />
      <span className="h-0.5 flex-1 rounded-full bg-primary" />
    </span>
  );
}

export function useSidebarSortableItem({
  scope,
  id,
  siblingIds,
  disabled = false,
  onReorder,
}: {
  scope?: string;
  id: string;
  siblingIds?: readonly string[];
  disabled?: boolean;
  onReorder?: (nextIds: string[]) => void;
}) {
  const context = useContext(SidebarDragContext);
  const canDrag = Boolean(
    context &&
    !disabled &&
    scope &&
    onReorder &&
    siblingIds &&
    siblingIds.length > 1,
  );

  const isDragging =
    Boolean(scope) &&
    context?.activeDrag?.scope === scope &&
    context?.activeDrag?.id === id;

  const dropEdge: DropEdge | null =
    Boolean(scope) &&
    context?.dropTarget?.scope === scope &&
    context?.dropTarget?.id === id
      ? (context?.dropTarget?.edge ?? null)
      : null;

  const dragHandleProps = useMemo(() => {
    if (!canDrag || !context || !scope) return {};
    return {
      draggable: true as const,
      onDragStart: (event: DragEvent<HTMLElement>) => {
        const target = event.target as HTMLElement | null;
        if (target?.closest("[data-no-drag='true']")) {
          event.preventDefault();
          return;
        }
        event.stopPropagation();
        event.dataTransfer.effectAllowed = "move";
        event.dataTransfer.setData(SIDEBAR_DRAG_MIME, id);
        context.startDrag(scope, id);
      },
      onDragEnd: (event: DragEvent<HTMLElement>) => {
        event.stopPropagation();
        context.endDrag();
      },
    };
  }, [canDrag, context, id, scope]);

  const dropContainerProps = useMemo(() => {
    if (!canDrag || !context || !scope || !siblingIds || !onReorder) return {};
    return {
      onDragOver: (event: DragEvent<HTMLElement>) => {
        const drag = context.activeDrag;
        if (!drag || drag.scope !== scope || drag.id === id) return;
        event.preventDefault();
        event.stopPropagation();
        event.dataTransfer.dropEffect = "move";
        const rect = event.currentTarget.getBoundingClientRect();
        const edge: DropEdge =
          event.clientY < rect.top + rect.height / 2 ? "before" : "after";
        const nextIds = computeReorderedIds(siblingIds, drag.id, id, edge);
        context.updateDropTarget(nextIds ? { scope, id, edge } : null);
      },
      onDragLeave: (event: DragEvent<HTMLElement>) => {
        if (!context.activeDrag || context.activeDrag.scope !== scope) return;
        if (event.currentTarget.contains(event.relatedTarget as Node | null)) {
          return;
        }
        if (
          context.dropTarget?.scope === scope &&
          context.dropTarget.id === id
        ) {
          context.updateDropTarget(null);
        }
      },
      onDrop: (event: DragEvent<HTMLElement>) => {
        const drag = context.activeDrag;
        if (!drag || drag.scope !== scope || drag.id === id) return;
        event.preventDefault();
        event.stopPropagation();
        const rect = event.currentTarget.getBoundingClientRect();
        const edge: DropEdge =
          event.clientY < rect.top + rect.height / 2 ? "before" : "after";
        const nextIds = computeReorderedIds(siblingIds, drag.id, id, edge);
        context.endDrag();
        if (nextIds) {
          onReorder(nextIds);
        }
      },
    };
  }, [canDrag, context, id, onReorder, scope, siblingIds]);

  return {
    canDrag,
    isDragging,
    dropEdge,
    dragHandleProps,
    dropContainerProps,
  };
}
