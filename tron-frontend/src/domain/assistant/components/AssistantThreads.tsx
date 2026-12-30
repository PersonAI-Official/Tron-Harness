import { Link } from "react-router";
import { useEffect, useState } from "react";
import { useInfiniteQuery, useQuery, useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { historyMessages, historyUserInputRequests, nativeUserInputBatchAnswer, pendingApprovalRequests, type ChatUserInputAnswer, type ChatUserInputLabels, type HistoryCursor, type SessionHistory } from "@personai/agent-ui-chat-core";
import { ChatPanel } from "@personai/agent-ui-chat-react";
import "@personai/agent-ui-chat-react/styles.css";
import "@/domain/chat/components/AgentChatWindow.css";
import { Button } from "@/components/ui/button";
import { Badge } from "@/components/ui/badge";
import { useChatHistoryLabels, useChatWorkRailLabels } from "@/domain/chat";
import { useLocalProfile } from "@/store/profileStore";
import { answerAssistantThreadInteraction, getAssistantThreadHistory, listAssistantThreads, sendAssistantThreadMessage, type AssistantThread } from "../api/assistantApi";
function uniqueById<T extends { id: string }>(values: T[]): T[] { return [...new Map(values.map(value => [value.id, value])).values()]; }
function mergePages(pages: SessionHistory[]): SessionHistory | null {
  if (!pages.length) return null;
  return { ...pages[0], runs: uniqueById(pages.flatMap(page => page.runs)), records: {
    messages: uniqueById(pages.flatMap(page => page.records.messages)).sort((a, b) => a.createdAtMs - b.createdAtMs),
    steps: uniqueById(pages.flatMap(page => page.records.steps)),
    toolInvocations: uniqueById(pages.flatMap(page => page.records.toolInvocations)),
    interactions: uniqueById(pages.flatMap(page => page.records.interactions)),
  } };
}
export function AssistantThreads({ assistantCode, active, requestedThread }: { assistantCode: string; active: boolean; requestedThread?: string | null }) {
  const { t } = useTranslation("pages"); const [selected, setSelected] = useState<string | null>(requestedThread ?? null);
  const query = useQuery({ queryKey: ["assistant-threads", assistantCode], queryFn: ({ signal }) => listAssistantThreads(assistantCode, signal), enabled: active, refetchInterval: active ? 5000 : false });
  useEffect(() => { setSelected(requestedThread ?? null); }, [requestedThread]);
  const thread = query.data?.find(item => item.sessionCode === selected);
  return <section className="space-y-3" aria-label={t("assistant.threads")}><h2 className="font-medium">{t("assistant.threads")}</h2>
    {query.isPending ? <p role="status">{t("assistant.loading")}</p> : null}{query.error ? <div role="alert">{query.error.message}<Button size="sm" variant="outline" onClick={() => void query.refetch()}>{t("assistant.retry")}</Button></div> : null}
    {thread ? <><div className="flex items-center justify-between gap-3"><span className="truncate text-sm">{thread.title ?? thread.sessionCode}</span><Button size="sm" variant="outline" onClick={() => setSelected(null)}>{t("assistant.backToThreads")}</Button></div><AssistantThreadHistory key={thread.sessionCode} assistantCode={assistantCode} thread={thread} active={active} /></> : <div className="divide-y divide-[var(--color-outline-variant)]">{query.data?.map(item => <div key={item.sessionCode} className="flex items-center gap-3 py-3"><span className="min-w-0 flex-1 truncate text-sm">{item.title ?? item.sessionCode}</span><Badge variant="outline">{t(`assistant.threadStatuses.${item.status}`, { defaultValue: item.status })}</Badge><Button size="sm" variant="outline" onClick={() => setSelected(item.sessionCode)}>{t("assistant.open")}</Button></div>)}{query.data?.length === 0 ? <p className="py-2 text-sm text-[var(--color-on-surface-variant)]">{t("assistant.noThreads")}</p> : null}</div>}
  </section>;
}
function AssistantThreadHistory({ assistantCode, thread, active }: { assistantCode: string; thread: AssistantThread; active: boolean }) {
  const { t } = useTranslation("pages"); const client = useQueryClient(); const [draft, setDraft] = useState(""); const [busy, setBusy] = useState(false); const [actionError, setActionError] = useState(""); const auth = useLocalProfile(); const historyLabels = useChatHistoryLabels(); const workRailLabels = useChatWorkRailLabels();
  const query = useInfiniteQuery({ queryKey: ["assistant-thread-history", assistantCode, thread.sessionCode], initialPageParam: null as HistoryCursor | null,
    queryFn: ({ signal, pageParam }) => getAssistantThreadHistory(assistantCode, thread.sessionCode, { limit: 100, cursor: pageParam }, signal), getNextPageParam: page => page.nextCursor ?? undefined,
    enabled: active, refetchInterval: active && (busy || thread.status === "Running" || thread.status === "AwaitingInput") ? 1500 : false });
  const history = mergePages(query.data?.pages ?? []); const messages = history ? historyMessages(history) : [];
  const userInputLabels: ChatUserInputLabels = {
    ariaLabel: t("chat.userInput.ariaLabel"), progress: (current, total) => t("chat.userInput.progress", { current, total }),
    back: t("chat.userInput.back"), next: t("chat.userInput.next"), continue: t("chat.userInput.continue"),
    confirm: t("chat.userInput.confirm"),
    approvalTitle: t("chat.userInput.approvalTitle"),
    approvalTool: t("chat.userInput.approvalTool"),
    approvalExecution: t("chat.userInput.approvalExecution"),
    approvalReason: t("chat.userInput.approvalReason"),
    approvalDirectory: t("chat.userInput.approvalDirectory"),
    approvalParameters: t("chat.userInput.approvalParameters"),
    approvalMissingDetails: t("chat.userInput.approvalMissingDetails"),
    approvalScope: t("chat.userInput.approvalScope"),
    approvalBatch: t("chat.userInput.approvalBatch"),
    approvalBatchHint: t("chat.userInput.approvalBatchHint"),
    approvalWaiting: t("chat.userInput.approvalWaiting"),
    approvalRetry: t("chat.userInput.approvalRetry"),
    approvalChange: t("chat.userInput.approvalChange"),
    responseSubmitted: t("chat.userInput.responseSubmitted"),
    approved: t("chat.userInput.approved"),
    rejected: t("chat.userInput.rejected"),
    approve: t("chat.userInput.approve"), reject: t("chat.userInput.reject"), continuing: t("chat.userInput.continuing"),
    otherOptionLabel: t("chat.userInput.otherOptionLabel"), otherOptionDescription: t("chat.userInput.otherOptionDescription"),
    skipOptionLabel: t("chat.userInput.skipOptionLabel"), skipOptionDescription: t("chat.userInput.skipOptionDescription"),
    otherAnswerPlaceholder: t("chat.userInput.otherAnswerPlaceholder"), otherAnswerAriaLabel: index => t("chat.userInput.otherAnswerAriaLabel", { index }),
  };
  const requests = history ? historyUserInputRequests(history, userInputLabels) : [];
  async function perform(action: () => Promise<unknown>) {
    if (busy) return;
    setBusy(true); setActionError("");
    try { await action(); }
    catch (error) { setActionError(error instanceof Error ? error.message : String(error)); }
    finally { setBusy(false); await Promise.all([query.refetch(), client.invalidateQueries({ queryKey: ["assistant-threads", assistantCode] })]); }
  }
  function send() {
    const content = draft.trim(); if (!content) return;
    void perform(async () => { await sendAssistantThreadMessage(assistantCode, thread.sessionCode, content); setDraft(""); });
  }
  function answer(answers: ChatUserInputAnswer[]) {
    const request = requests[0]; if (!request) return;
    void perform(async () => {
      const entries = nativeUserInputBatchAnswer(pendingApprovalRequests(request, requests), answers).resume;
      if (!entries?.length) throw new Error(t("chat.userInput.ariaLabel"));
      await answerAssistantThreadInteraction(assistantCode, thread.sessionCode, entries.map(entry => ({interactionId:entry.interruptId, value:entry.payload})));
    });
  }
  return <div className="space-y-3">{query.error ? <div role="alert">{query.error.message}<Button size="sm" variant="outline" onClick={() => void query.refetch()}>{t("assistant.retry")}</Button></div> : null}
    {actionError ? <p role="alert">{actionError}</p> : null}
    <div className="flex h-[min(65dvh,800px)] min-h-80 flex-col"><ChatPanel disabledInput={query.isPending || busy || thread.status === "Running" || requests.length > 0} draft={draft} onDraftChange={setDraft} onSend={send} sending={busy} sendDisabled={!draft.trim()} userInputRequest={requests[0] ?? null} userInputRequests={requests} userInputLabels={userInputLabels} userInputAnswerPending={busy} onAnswerUserInput={answer} currentUserDisplayName={auth.session?.user.displayName || auth.session?.user.username || ""} messages={messages} historyLabels={historyLabels} workRailLabels={workRailLabels} historyLoading={query.isPending} historyLoadingOlder={query.isFetchingNextPage} onLoadOlderHistory={query.hasNextPage ? () => void query.fetchNextPage() : undefined} showStop={false} showHeader={false} title={thread.title ?? thread.sessionCode}
      session={{ id: thread.sessionCode, sessionId: history?.sessionId ?? thread.sessionCode, title: thread.title ?? thread.sessionCode, status: "ACTIVE", createdAt: history?.runs[0] ? new Date(history.runs[0].startedAtMs).toISOString() : "", updatedAt: "" }} />
    </div><div className="flex justify-end gap-2"><Button size="sm" variant="ghost" nativeButton={false} render={<Link to={`/settings/observability/traces?category=Agent&sessionCode=${encodeURIComponent(thread.sessionCode)}`} />}>{t("assistant.viewTraces")}</Button><Button size="sm" variant="ghost" onClick={() => void query.refetch()}>{t("assistant.refresh")}</Button></div>
  </div>;
}
