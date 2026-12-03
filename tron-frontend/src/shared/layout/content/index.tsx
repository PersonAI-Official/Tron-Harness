import { Dispatch, memo, type Ref, SetStateAction, type ReactNode } from "react";

import { ResizablePanel, ResizablePanelGroup } from "@/components/ui/resizable";

import { Panel } from "./Panel";
import BottomPanel, { type BottomPanelHandle } from "./BottomPanel";

interface ContentProps {
  children: ReactNode;
  sessionCode?: string;
  workspaceCode?: string;
  draftDirectoryCode?: string;
  draftProjectCode?: string;
  bottomPanelRef?: Ref<BottomPanelHandle>;
  contentClassName?: string;
  showBottomPanel?: boolean;
  changeBottomPanel?: Dispatch<SetStateAction<boolean>>;
}

export const Content = memo(function Content({
  children,
  sessionCode,
  workspaceCode,
  draftDirectoryCode,
  draftProjectCode,
  bottomPanelRef,
  contentClassName,
  showBottomPanel,
  changeBottomPanel
}: ContentProps) {
  return (
    <ResizablePanelGroup orientation="vertical" className="h-full w-full">
      <ResizablePanel defaultSize="75%">
        <Panel
          contentClassName={contentClassName}
        >
          {children}
        </Panel>
      </ResizablePanel>
      <BottomPanel
        ref={bottomPanelRef}
        sessionCode={sessionCode}
        workspaceCode={workspaceCode}
        draftDirectoryCode={draftDirectoryCode}
        draftProjectCode={draftProjectCode}
        changeBottomPanel={changeBottomPanel}
        visible={showBottomPanel ?? false}
      />
    </ResizablePanelGroup>
  );
});
