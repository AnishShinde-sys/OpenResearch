import { Check, X } from "lucide-react";
import type { ProjectExperiment, Run } from "@/api/api";
import type { Experiment as PostTrainingRecord } from "@/api/api.gen";
import { Button, InlineLink } from "@/components/ui";
import { cn } from "@/components/ui/cn";
import { m } from "@/paraglide/messages.js";
import { getLocale } from "@/paraglide/runtime.js";
import { autoDir, fmtNumber, ltr } from "@/utils/i18n";
import { pickingResult, type PostTrainingSummary as Summary } from "@/utils/runs/experimentLineageModel";
import { runDisplay } from "@/utils/runs/runDisplay";
import { capitalized } from "@/utils/runs/monitor/words";
import { tabOpenGestureHandlers, type TabOpenIntent } from "@/utils/tabPreview";
import { StatusBadge } from "./StatusBadge";

const fmtScore = (score: number) => new Intl.NumberFormat(getLocale(), { style: "percent", maximumFractionDigits: 1 }).format(score);

function ScoreChange({ score, inputScore }: { score: number; inputScore: number }) {
  const delta = new Intl.NumberFormat(getLocale(), { maximumFractionDigits: 1, signDisplay: "exceptZero" }).format((score - inputScore) * 100);
  return <span className="whitespace-nowrap text-subtext tabular-nums">{m.posttrain_change({ delta: ltr(delta) })}</span>;
}

const OUTCOMES = {
  selected: { icon: Check, tone: "text-accent-green", label: m.posttrain_selected },
  not_selected: { icon: X, tone: "text-subtext", label: m.posttrain_not_selected },
  failed: { icon: X, tone: "text-accent-red", label: m.posttrain_run_failed },
};

function OutcomeMark({ outcome }: { outcome: keyof typeof OUTCOMES }) {
  const { icon: Icon, tone, label } = OUTCOMES[outcome];
  return (
    <span className="inline-flex shrink-0 items-center gap-1 whitespace-nowrap font-medium text-text">
      <Icon size={14} strokeWidth={2.5} className={tone} aria-hidden="true" />
      {label()}
    </span>
  );
}

export function PostTrainingSummary({ summary: { method, test, best, outcome }, className }: { summary: Summary; className?: string }) {
  return (
    <span className={cn("flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-text", className)}>
      {method && <span className="text-subtext">{method}</span>}
      {best && (
        <span className="inline-flex items-center gap-1.5" title={m.posttrain_best_score_hint({ score: ltr(fmtScore(best.inputScore)) })}>
          <span className="sr-only">{m.posttrain_best_score()}</span>
          <span className="font-medium tabular-nums">{fmtScore(best.score)}</span>
          <ScoreChange {...best} />
          {test && <span className="text-subtext wrap-anywhere">{ltr(test)}</span>}
        </span>
      )}
      {outcome && <OutcomeMark outcome={outcome} />}
    </span>
  );
}

export function PostTrainingDetails({ record, runs, source, chatDeleted, onOpenExperiment, onDraftInChat }: {
  record: PostTrainingRecord;
  runs: Run[];
  source: ProjectExperiment | null;
  chatDeleted: boolean;
  onOpenExperiment: (id: string, intent: TabOpenIntent) => void;
  onDraftInChat: (sessionId: string, text: string) => void;
}) {
  const { plan, input, finalTest } = record;
  const finalRun = runs.find((run) => run.id === finalTest?.runId);
  return (
    <>
      <h2>{m.posttrain_heading()}</h2>
      <dl className="m-0 grid grid-cols-[max-content_minmax(0,_1fr)] gap-x-5 gap-y-2 text-sm [&_dt]:text-subtext [&_dd]:m-0 [&_dd]:text-text [&_dd]:wrap-anywhere">
        <dt>{m.posttrain_goal()}</dt>
        <dd>{plan.goal}</dd>
        {plan.method && (
          <>
            <dt>{m.posttrain_method()}</dt>
            <dd>{plan.method.toUpperCase()}</dd>
          </>
        )}
        <dt>{m.posttrain_started_from()}</dt>
        <dd className="flex flex-wrap items-center gap-x-3 gap-y-1">
          <span>{input.checkpointId ? m.posttrain_checkpoint({ name: ltr(input.checkpointId) }) : m.posttrain_base_model({ name: ltr(input.baseModel) })}</span>
          {source && source.id === input.sourceExperimentId && (
            <InlineLink type="button" {...tabOpenGestureHandlers<HTMLButtonElement>((intent) => onOpenExperiment(source.id, intent))}>
              {source.title || source.slug}
            </InlineLink>
          )}
        </dd>
        {plan.test && (
          <>
            <dt>{m.posttrain_picking_test()}</dt>
            <dd>{ltr(plan.test)}</dd>
          </>
        )}
        {plan.note && (
          <>
            <dt>{m.posttrain_notes()}</dt>
            <dd className="whitespace-pre-wrap">{plan.note}</dd>
          </>
        )}
        {finalTest && (
          <>
            <dt>{m.posttrain_final_test()}</dt>
            <dd>{typeof finalTest.score === "number" ? <span className="font-medium tabular-nums">{fmtScore(finalTest.score)}</span>
              : finalRun && <StatusBadge {...runDisplay(finalRun)} />}</dd>
          </>
        )}
      </dl>
      {record.runs.map((planned, index) => {
        const run = runs.find(({ id }) => id === planned.runId);
        const result = pickingResult(planned);
        const inputScore = result?.inputScore;
        const number = ltr(fmtNumber(index + 1));
        return (
          <div key={planned.runId} className="mt-4 text-sm">
            <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
              <h3 className="m-0 text-sm font-medium text-text">{capitalized(m.run_number({ number }))}</h3>
              {run && <StatusBadge {...runDisplay(run)} />}
              <span className="text-subtext">{typeof inputScore === "number" ? m.posttrain_started_at({ score: ltr(fmtScore(inputScore)) }) : m.posttrain_no_score()}</span>
            </div>
            {planned.note && <p className="m-0 mt-1 text-subtext whitespace-pre-wrap wrap-anywhere">{planned.note}</p>}
            {result && (
              <ul className="m-0 mt-1 list-none divide-y divide-border-variant p-0" aria-label={m.posttrain_checkpoints_of({ number })}>
                {result.checkpoints.map((saved) => (
                  <li key={saved.id} className="grid grid-cols-[minmax(0,_1fr)_3.5rem_6rem_max-content] items-center gap-x-3 gap-y-1 py-1.5 @max-lg:grid-cols-[minmax(0,_1fr)_max-content_max-content]">
                    <span className="flex min-w-0 flex-wrap items-center gap-x-2 @max-lg:col-span-3">
                      <code className="min-w-0 text-xs text-text wrap-anywhere">{saved.id}</code>
                      {record.selectedRunId === planned.runId && record.outputCheckpointId === saved.id && <OutcomeMark outcome="selected" />}
                    </span>
                    <span className="font-medium text-text tabular-nums">{typeof saved.score === "number" && fmtScore(saved.score)}</span>
                    <span>{typeof saved.score === "number" && typeof inputScore === "number" && <ScoreChange score={saved.score} inputScore={inputScore} />}</span>
                    <Button
                      size="small"
                      disabled={chatDeleted}
                      aria-label={m.posttrain_continue_label({ checkpoint: autoDir(saved.id), number })}
                      onClick={() => onDraftInChat(record.orchestratorChatId, m.posttrain_continue_draft({ checkpoint: saved.id, run: planned.runId, experiment: record.experimentId }))}
                    >
                      {m.posttrain_continue()}
                    </Button>
                  </li>
                ))}
              </ul>
            )}
          </div>
        );
      })}
      {chatDeleted && <p className="mb-0 mt-3 text-sm text-subtext">{m.posttrain_chat_deleted()}</p>}
    </>
  );
}
