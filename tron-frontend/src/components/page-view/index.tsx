import { useCallback, useEffect, useRef } from "react";

import {
    TargetPageFrame,
    type TargetPageFrameHandle,
    type TargetPageFrameInspectionResult,
} from "./TargetPageFrame";

export interface PageViewProps {
  inspectionMode?: boolean;
  onInspectionConfirm?: (result: TargetPageFrameInspectionResult) => void;
  onUrlChange?: (url: string) => void;
  pageId?: string;
  partition?: string;
  url: string;
}

export function PageView({ inspectionMode = false, onInspectionConfirm, onUrlChange, pageId, partition, url }: PageViewProps) {
    const frameRef = useRef<TargetPageFrameHandle | null>(null);
    const reportedUrlsRef = useRef<string[]>([]);

    useEffect(() => {
        const normalizedUrl = url.trim();
        const matchIndex = reportedUrlsRef.current.indexOf(normalizedUrl);
        if (matchIndex !== -1) {
            reportedUrlsRef.current.splice(0, matchIndex + 1);
            return;
        }
        reportedUrlsRef.current = [];
        frameRef.current?.open(normalizedUrl);
    }, [url]);

    const handleUrlChange = useCallback((nextUrl: string) => {
        const normalized = nextUrl.trim();
        if (normalized) {
            reportedUrlsRef.current.push(normalized);
            if (reportedUrlsRef.current.length > 10) {
                reportedUrlsRef.current.splice(0, reportedUrlsRef.current.length - 10);
            }
        }
        onUrlChange?.(nextUrl);
    }, [onUrlChange]);

    return <TargetPageFrame initialUrl={url} inspectionMode={inspectionMode} ref={frameRef} onInspectionConfirm={inspectionMode ? onInspectionConfirm : undefined} onUrlChange={handleUrlChange} pageId={pageId} partition={partition} />;
}

export type { TargetPageFrameInspectionResult };
