import * as DateTime from "effect/DateTime";
import * as Effect from "effect/Effect";
import * as Layer from "effect/Layer";
import * as Stream from "effect/Stream";
import {
  CommandId,
  type ModelSelection,
  type OrchestrationV2DomainEvent,
  type ServerSettings as ServerSettingsValue,
  type ThreadId,
} from "@t3tools/contracts";
import { isNearlyUsed, nextPriorityAccount } from "@t3tools/shared/usageLimits";
import * as ProviderRegistry from "../provider/ProviderRegistry.ts";
import * as DueHint from "../scheduling/DueHint.ts";
import * as Scheduler from "../scheduling/Scheduler.ts";
import { forkParked } from "../serverActivation.ts";
import * as ServerSettings from "../serverSettings.ts";
import * as ProjectionStore from "./ProjectionStore.ts";
import * as Orchestrator from "./Orchestrator.ts";
import * as ThreadManagement from "./ThreadManagementService.ts";
import { routineSpan } from "@t3tools/shared/observability";
import {
  ACCOUNT_SWITCH_WINDOW_MS,
  accountSwitchCommand,
  limitRecoveryCommand,
} from "./usageLimitRecovery.ts";

// Without a reported reset, try the account again after this long.
const UNKNOWN_RESET_MS = 30 * 60 * 1000;

const accountKey = (selection: Pick<ModelSelection, "instanceId" | "model">) =>
  JSON.stringify([selection.instanceId, selection.model]);

// Events that can make a thread a candidate or change its command; streaming items cannot.
const affectsLimitRecovery = (event: OrchestrationV2DomainEvent) =>
  event.type.startsWith("thread.") ||
  event.type === "run.created" ||
  event.type === "run.updated" ||
  event.type === "runtime-request.updated" ||
  event.type.startsWith("provider-session.") ||
  (event.type === "turn-item.updated" && event.payload.type === "error");

const makeSweep = Effect.gen(function* () {
  const projections = yield* ProjectionStore.ProjectionStoreV2;
  const threads = yield* ThreadManagement.ThreadManagementService;
  const orchestrator = yield* Orchestrator.OrchestratorV2;
  const settings = yield* ServerSettings.ServerSettingsService;
  const providers = yield* ProviderRegistry.ProviderRegistry;
  const due = DueHint.make();
  // A provider's usage snapshot can trail its refusal, so a refusal seen here also counts.
  // Otherwise two limited accounts could hand a thread back and forth.
  const limitedUntil = new Map<string, number>();
  // Threads whose turn just ended. Usage snapshots arrive later, so each is checked for a while.
  const finishedAt = new Map<ThreadId, number>();

  /** Moves a thread off a nearly used account between turns, so its next message is not cut off. */
  const leaveNearlyUsedAccounts = Effect.fn("UsageLimitRecoveryWorker.leaveNearlyUsedAccounts")(
    function* (preferences: ServerSettingsValue, now: DateTime.Utc) {
      const nowMs = DateTime.toEpochMillis(now);
      for (const [threadId, endedAt] of finishedAt) {
        if (!preferences.accountPriority?.length || nowMs - endedAt > ACCOUNT_SWITCH_WINDOW_MS) {
          finishedAt.delete(threadId);
          continue;
        }
        yield* Effect.gen(function* () {
          const shell = yield* projections.getThreadShell(threadId);
          if (
            shell === null ||
            shell.archivedAt !== null ||
            shell.settledOverride === "settled" ||
            shell.lineage.relationshipToParent === "subagent" ||
            !preferences.accountPriority?.some(
              (selection) => selection.instanceId === shell.modelSelection.instanceId,
            )
          ) {
            finishedAt.delete(threadId);
            return;
          }
          if (shell.activeRunId !== null || shell.pendingRuntimeRequest !== null) return;
          const current = shell.modelSelection;
          const available = yield* providers.getProviders;
          const provider = available.find((entry) => entry.instanceId === current.instanceId);
          if (!isNearlyUsed(provider, nowMs, current.model)) return;
          const next = nextPriorityAccount({
            limitedInstanceId: current.instanceId,
            settings: preferences,
            providers: available,
            now: nowMs,
            projectId: shell.projectId,
            isLimited: (selection) => (limitedUntil.get(accountKey(selection)) ?? 0) > nowMs,
            requireSpare: true,
          });
          if (next === null) return;
          yield* threads.dispatch({
            type: "thread.model-selection.set",
            commandId: CommandId.make(`limit-near-switch:${threadId}:${shell.latestRunId}`),
            threadId,
            modelSelection: next,
          });
          finishedAt.delete(threadId);
          yield* Effect.logInfo("orchestration-v2.limit-recovery.nearly-used-account-left", {
            threadId,
            from: current.instanceId,
            to: next.instanceId,
          });
        }).pipe(
          Effect.catchCause((cause) =>
            Effect.logWarning("orchestration-v2.limit-recovery.account-switch-failed", {
              threadId,
              cause,
            }),
          ),
        );
      }
    },
  );

  const switchAccounts = Effect.fn("UsageLimitRecoveryWorker.switchAccounts")(function* (
    preferences: ServerSettingsValue,
    now: DateTime.Utc,
  ) {
    const switched = new Set<ThreadId>();
    if (!preferences.accountPriority?.length) return switched;
    const nowMs = DateTime.toEpochMillis(now);
    const limited = yield* projections.getLimitRecoveryCandidates({
      now,
      autoResume: false,
      snooze: false,
      activeLimitsOnly: true,
    });
    for (const thread of limited) {
      const failedAt = DateTime.toEpochMillis(thread.latestRunCompletedAt ?? thread.updatedAt);
      const resetMs = Date.parse(thread.usageLimitResetAt ?? "");
      const until = Number.isFinite(resetMs) ? resetMs : failedAt + UNKNOWN_RESET_MS;
      const key = accountKey({
        instanceId: thread.providerInstanceId,
        model: thread.latestRunModel,
      });
      limitedUntil.set(key, Math.max(until, limitedUntil.get(key) ?? 0));
    }
    for (const thread of limited) {
      if (
        thread.latestRunId === null ||
        thread.latestRunCompletedAt == null ||
        nowMs - DateTime.toEpochMillis(thread.latestRunCompletedAt) > ACCOUNT_SWITCH_WINDOW_MS
      )
        continue;
      const runId = thread.latestRunId;
      yield* Effect.gen(function* () {
        const shell = yield* projections.getThreadShell(thread.id);
        if (
          shell === null ||
          shell.latestRunId !== runId ||
          shell.archivedAt !== null ||
          shell.settledOverride === "settled" ||
          shell.pendingRuntimeRequest !== null ||
          // The agent that started a subagent hears of its failure and decides what to do.
          shell.lineage.relationshipToParent === "subagent" ||
          (shell.snoozedUntil != null && DateTime.toEpochMillis(shell.snoozedUntil) > nowMs)
        )
          return;
        const next = nextPriorityAccount({
          limitedInstanceId: thread.providerInstanceId,
          settings: preferences,
          providers: yield* providers.getProviders,
          now: nowMs,
          projectId: shell.projectId,
          isLimited: (selection) => (limitedUntil.get(accountKey(selection)) ?? 0) > nowMs,
        });
        if (next === null) return;
        yield* threads.dispatch(accountSwitchCommand(thread, runId, next));
        switched.add(thread.id);
        yield* Effect.logInfo("orchestration-v2.limit-recovery.account-switched", {
          threadId: thread.id,
          from: thread.providerInstanceId,
          to: next.instanceId,
        });
        // The limit held any queued messages; continuing the thread releases them, as Resume does.
        const { runs } = yield* projections.getThreadRecords(thread.id, ["runs"], {
          runStatuses: ["queued"],
        });
        if (runs.some((run) => run.queueHeld === true)) {
          yield* threads.dispatch({
            type: "queue.resume",
            commandId: CommandId.make(`limit-switch-queue:${thread.id}:${runId}`),
            threadId: thread.id,
          });
        }
      }).pipe(
        Effect.catchCause((cause) =>
          Effect.logWarning("orchestration-v2.limit-recovery.account-switch-failed", {
            threadId: thread.id,
            cause,
          }),
        ),
      );
    }
    return switched;
  });

  yield* forkParked(
    Stream.runForEach(orchestrator.streamReactorEvents("withTurnItems"), (event) => {
      if (event.type === "run.updated" && event.payload.status === "completed") {
        finishedAt.set(event.threadId, DateTime.toEpochMillis(event.occurredAt));
      }
      return affectsLimitRecovery(event) ? due.invalidate : Effect.void;
    }),
  );
  yield* forkParked(Stream.runForEach(settings.streamChanges, () => due.invalidate));
  yield* forkParked(
    Stream.runForEach(providers.streamChanges, () =>
      finishedAt.size > 0 ? due.invalidate : Effect.void,
    ),
  );
  return Effect.fn("UsageLimitRecoveryWorker.sweep", { attributes: routineSpan })(function* () {
    const now = yield* DateTime.now;
    const nowMs = DateTime.toEpochMillis(now);
    if (yield* due.isIdle(nowMs)) return;
    const readVersion = yield* due.version;
    const preferences = yield* settings.getSettings;
    const switched = yield* switchAccounts(preferences, now);
    yield* leaveNearlyUsedAccounts(preferences, now);
    const candidates = yield* projections.getLimitRecoveryCandidates({
      now,
      autoResume: preferences.autoResumeLimitedThreads,
      snooze: preferences.snoozeLimitedThreads,
    });
    let acted = switched.size > 0;
    for (const thread of candidates) {
      if (switched.has(thread.id)) continue;
      const command = limitRecoveryCommand(
        thread,
        preferences.autoResumeLimitedThreads,
        nowMs,
        preferences.snoozeLimitedThreads,
      );
      if (command === null) continue;
      acted = true;
      yield* Effect.gen(function* () {
        if (command.type === "thread.metadata.update" && command.limitRecovery != null) {
          yield* orchestrator.autoArmLimitRecovery({
            commandId: command.commandId,
            threadId: command.threadId,
            limitRecovery: command.limitRecovery,
          });
        } else {
          yield* threads.dispatch(command);
        }
      }).pipe(
        Effect.catchCause((cause) =>
          Effect.logWarning("orchestration-v2.limit-recovery.dispatch-failed", {
            threadId: thread.id,
            cause,
          }),
        ),
      );
    }
    // A sweep that acted, or failed to, re-checks on the next tick.
    if (acted) return;
    const wakeAt = yield* projections.getLimitRecoveryWakeAt(now);
    yield* due.record(readVersion, wakeAt ?? Infinity, nowMs);
  });
});

export const layer = Layer.effectDiscard(
  Effect.gen(function* () {
    const sweep = yield* makeSweep;
    const scheduler = yield* Scheduler.Scheduler;
    yield* scheduler.register("usage-limit-recovery", sweep());
  }),
);
