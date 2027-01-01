import { Button } from "@/components/ui";
import type { ResearchView } from "@/api/api.gen";
import { m } from "@/paraglide/messages.js";
import { autoDir, ltr } from "@/utils/i18n";

export function ResearchGoal({ research, busy, onRetry }: { research: ResearchView | null | undefined; busy: boolean; onRetry: () => void }) {
  if (!research) return <div role="alert" className="px-4 py-2 text-sm text-accent-red">{m.common_failed_to_load({ error: m.chat_panel_goal() })}<Button size="small" onClick={onRetry}>{m.app_retry()}</Button></div>;
  if (!research.goal || !research.progress) return null;
  const { progress } = research;
  const status = research.active && busy ? m.chat_status_working() : {
    continue: m.chat_status_working(),
    wait: m.chat_queued_waiting(),
    blocked: m.chat_status_input(),
    complete: m.subagent_status_finished(),
    stopped: m.subagent_status_stopped(),
  }[progress.status];
  return (
    <details className="min-w-0 shrink-0 border-b border-border-variant px-4 py-2 text-sm text-subtext">
      <summary className="cursor-pointer wrap-anywhere">
        {m.chat_panel_goal()}: {autoDir(research.goal)} · {status}
      </summary>
      <div className="max-h-72 overflow-y-auto">
        <p className="mt-2 whitespace-pre-wrap wrap-anywhere">{autoDir(progress.summary)}</p>
        {progress.nextStep && <p className="mt-1 whitespace-pre-wrap wrap-anywhere">{autoDir(progress.nextStep)}</p>}
        {progress.limits && <p className="mt-1 whitespace-pre-wrap wrap-anywhere">{autoDir(progress.limits)}</p>}
        {progress.evidence.length > 0 && (
          <ul className="mt-1 list-inside list-disc">
            {progress.evidence.map((evidence) => <li key={evidence} className="wrap-anywhere">{ltr(evidence)}</li>)}
          </ul>
        )}
      </div>
    </details>
  );
}
