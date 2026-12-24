import type { OrchestrationV2DomainEvent, ThreadId } from "@t3tools/contracts";
import type { ActivityEvent } from "@t3tools/shared/activityLog";
import * as DateTime from "effect/DateTime";
import * as Effect from "effect/Effect";
import * as Layer from "effect/Layer";
import * as Option from "effect/Option";
import * as Stream from "effect/Stream";

import * as Orchestrator from "../orchestration-v2/Orchestrator.ts";
import * as ProjectionStore from "../orchestration-v2/ProjectionStore.ts";
import * as ProjectStore from "../orchestration-v2/ProjectStore.ts";
import { forkParked } from "../serverActivation.ts";
import * as ActivityLog from "./ActivityLog.ts";

type ThreadAction = Extract<ActivityEvent, { type: "thread" }>["action"];

// The app calls a settled thread archived: that is the group it moves to.
function actionOf(event: OrchestrationV2DomainEvent, since: DateTime.Utc): ThreadAction | null {
  switch (event.type) {
    case "thread.created":
      return "created";
    case "thread.settled":
    case "thread.archived":
      return "archived";
    case "run.updated": {
      const { startedAt, completedAt, status } = event.payload;
      // An ended run is written again later, such as after a restart.
      if (startedAt === null || completedAt === null) return null;
      if (DateTime.isLessThan(completedAt, since)) return null;
      if (status === "completed") return "finished";
      if (status === "failed") return "failed";
      return status === "interrupted" ? "stopped" : null;
    }
    default:
      return null;
  }
}

/** Logs threads as they are created, finished and archived, whichever window or agent did it. */
export const layer = Layer.effectDiscard(
  Effect.gen(function* () {
    const engine = yield* Orchestrator.OrchestratorV2;
    const threads = yield* ProjectionStore.ProjectionStoreV2;
    const projects = yield* ProjectStore.ProjectStoreV2;
    const log = yield* ActivityLog.ActivityLog;
    const since = yield* DateTime.now;
    const endedRuns = new Map<ThreadId, string>();

    // Runs for every domain event, token deltas included; most return before reading anything.
    const handle = Effect.fnUntraced(
      function* (event: OrchestrationV2DomainEvent) {
        const action = actionOf(event, since);
        if (action === null) return;
        if (event.type === "run.updated") {
          if (endedRuns.get(event.threadId) === event.payload.id) return;
          endedRuns.set(event.threadId, event.payload.id);
        }
        const thread = yield* threads.getThread(event.threadId);
        // Agents' helper threads are not something the owner did.
        if (thread.lineage.relationshipToParent === "subagent") return;
        const project = Option.getOrNull(yield* projects.get(thread.projectId));
        yield* log.append([
          {
            at: DateTime.formatIso(event.occurredAt),
            type: "thread",
            action,
            threadId: thread.id,
            ...(project === null ? {} : { project: project.title.slice(0, 200) }),
          },
        ]);
      },
      (effect) =>
        effect.pipe(
          Effect.catchCause((cause) =>
            Effect.logWarning("Could not log a thread's activity", { cause }),
          ),
        ),
    );

    yield* forkParked(
      Stream.runForEach(engine.streamDomainEvents, handle).pipe(
        Effect.catchCause((cause) => Effect.logWarning("Thread activity stopped", { cause })),
      ),
    );
  }),
);
