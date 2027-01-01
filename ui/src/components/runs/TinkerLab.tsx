import { useQuery } from "@tanstack/react-query";
import { GitBranch, FlaskConical } from "lucide-react";
import { useWorkspace } from "@/hooks/useWorkspace";
import { Button, Spinner } from "@/components/ui";
import { m } from "@/paraglide/messages.js";
import { autoDir, ltr } from "@/utils/i18n";
import { tabOpenGestureHandlers, type TabOpenIntent } from "@/utils/tabPreview";

export function TinkerLab({ projectId, experimentId, sessionId, onOpenExperiment, onOpenChat }: {
  projectId: string;
  experimentId?: string;
  sessionId?: string | null;
  onOpenExperiment?: (id: string, intent: TabOpenIntent) => void;
  onOpenChat?: (id: string) => void;
}) {
  const { call, queries, queryClient, dialogs } = useWorkspace();
  const query = queries.getTinkerLabQuery(projectId);
  const { data, error, isPending, refetch } = useQuery(query);
  const experiments = useQuery(queries.listExperimentsQuery(projectId)).data ?? [];
  const name = (id: string) => experiments.find((e) => e.id === id)?.title || experiments.find((e) => e.id === id)?.slug || id;
  const lab = data?.lab;
  const selected = data?.checkpoints.find((c) => c.id === lab?.selectedCheckpoint);
  const checkpoints = data?.checkpoints.filter((c) => !experimentId || c.experimentId === experimentId) ?? [];
  const source = data?.checkpoints.find((c) => data.branches.some((b) => b.experimentId === experimentId && b.checkpointId === c.id));
  const refresh = async () => {
    await queryClient.invalidateQueries({ queryKey: query.queryKey });
    await queryClient.invalidateQueries({ queryKey: queries.listExperimentsQuery(projectId).queryKey });
  };

  if (isPending) return <div className="px-4 py-2 text-subtext"><Spinner /></div>;
  if (error) return <div role="alert" className="px-4 py-2 text-sm text-accent-red">{error.message}<Button size="small" onClick={() => void refetch()}>{m.app_retry()}</Button></div>;
  if (!lab) return experimentId ? null : <p className="px-4 py-2 text-xs text-muted">{m.lab_start_hint()}</p>;

  return (
    <details className="shrink-0 px-4 py-2 text-sm border-b border-border-variant" open={experimentId ? true : undefined}>
      <summary className="cursor-pointer text-subtext focus-visible:outline-2 focus-visible:outline-focus">
        <FlaskConical size={14} className="inline me-1.5" />{m.lab_title()} · {ltr(lab.baseModel)}
        {selected && <span className="ms-2 text-accent-green">{m.lab_selected()}: {autoDir(name(selected.experimentId))}</span>}
      </summary>
      <div className="max-h-72 overflow-y-auto py-3 space-y-3">
        {!experimentId && <>
          <p>{autoDir(lab.goal)}</p>
          <p className="text-subtext whitespace-pre-wrap">{autoDir(lab.evaluation)}</p>
          {lab.selectionReason && <p className="text-subtext whitespace-pre-wrap">{autoDir(lab.selectionReason)}</p>}
          {lab.sessionId && lab.sessionId !== sessionId && onOpenChat && <Button size="small" onClick={() => lab.sessionId && onOpenChat(lab.sessionId)}>{m.lab_orchestrator()}</Button>}
        </>}
        {source && <p className="text-subtext break-all">{m.lab_input()}: <code dir="ltr">{source.path}</code></p>}
        {!checkpoints.length && <p className="text-muted">{m.lab_no_checkpoints()}</p>}
        {checkpoints.map((checkpoint) => (
          <div key={checkpoint.id} className="space-y-1.5" role="group" aria-label={checkpoint.path}>
            <div className="flex flex-wrap items-center gap-2">
              {onOpenExperiment && <Button size="small" variant="ghost" {...tabOpenGestureHandlers<HTMLButtonElement>((intent) => onOpenExperiment(checkpoint.experimentId, intent))}>{autoDir(name(checkpoint.experimentId))}</Button>}
              {checkpoint.id === lab.selectedCheckpoint && <span className="text-accent-green">{m.lab_selected()}</span>}
            </div>
            <code className="block break-all text-xs text-subtext" dir="ltr">{checkpoint.path}</code>
            <p className="whitespace-pre-wrap text-subtext">{autoDir(checkpoint.note)}</p>
            <div className="flex flex-wrap gap-2">
              <Button size="small" onClick={() => dialogs.showTextDialog({
                title: m.lab_branch(), description: ltr(checkpoint.path), confirmLabel: m.lab_branch(), onCancel: "close",
                validateInput: (value) => value.trim().length > 0,
                onConfirm: async (title) => {
                  const result = await call("lab.update", { id: projectId }, { action: "branch", checkpoint: checkpoint.id, title });
                  await refresh();
                  if (result.experiment) onOpenExperiment?.(result.experiment.id, "keepOpen");
                },
              })}><GitBranch size={14} />{m.lab_branch()}</Button>
              <Button size="small" disabled={checkpoint.id === lab.selectedCheckpoint} onClick={() => dialogs.showTextDialog({
                title: m.lab_select(), description: m.lab_reason(), type: "multiline", confirmLabel: m.lab_select(), onCancel: "close",
                validateInput: (value) => value.trim().length > 0,
                onConfirm: async (reason) => { await call("lab.update", { id: projectId }, { action: "select", checkpoint: checkpoint.id, reason }); await refresh(); },
              })}>{m.lab_select()}</Button>
            </div>
          </div>
        ))}
      </div>
    </details>
  );
}
