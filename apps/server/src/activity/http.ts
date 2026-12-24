import { AuthAccessWriteScope } from "@t3tools/contracts";
import { ACTIVITY_PATH, ActivityRequest } from "@t3tools/shared/activityLog";
import * as ByteSize from "effect/ByteSize";
import * as Effect from "effect/Effect";
import * as Layer from "effect/Layer";
import {
  HttpIncomingMessage,
  HttpRouter,
  HttpServerRequest,
  HttpServerRespondable,
  HttpServerResponse,
} from "effect/http";

import { authenticateRawRouteWithScope } from "../http.ts";
import * as ActivityLog from "./ActivityLog.ts";
import * as IdeaBox from "./IdeaBox.ts";

const MAX_BODY_BYTES = 256 * 1024;

const answer = Effect.fnUntraced(function* (request: ActivityRequest) {
  const log = yield* ActivityLog.ActivityLog;
  const box = yield* IdeaBox.IdeaBox;
  switch (request.op) {
    case "log":
      yield* log.append(request.events);
      return {};
    case "read":
      return { events: yield* log.read(request.since) };
    case "clear":
      yield* log.clear;
      return {};
    case "ideas":
      return { ideas: yield* box.list };
    case "idea.add":
      return { ideas: yield* box.add(request) };
    case "idea.done":
      return { ideas: yield* box.setDone(request.source, request.done) };
    case "idea.delete":
      return { ideas: yield* box.remove(request.source) };
  }
});

/**
 * The activity log and the idea box, for the owner only. Outside the shared API contract, which
 * the phone app pins. `access:write` is the scope that manages who may enter, so a client that was
 * let in for less cannot read what the owner does; guest links have no session at all.
 */
export const routeLayer = HttpRouter.add(
  "POST",
  ACTIVITY_PATH,
  Effect.gen(function* () {
    yield* authenticateRawRouteWithScope(AuthAccessWriteScope);
    const http = yield* HttpServerRequest.HttpServerRequest;
    // A page on another local port shares the cookie. Asking for JSON makes its browser ask first.
    if (!http.headers["content-type"]?.startsWith("application/json")) {
      return HttpServerResponse.empty({ status: 415 });
    }
    const request = yield* HttpServerRequest.schemaBodyJson(ActivityRequest);
    return HttpServerResponse.jsonUnsafe(yield* answer(request));
  }).pipe(
    Effect.provideService(HttpIncomingMessage.MaxBodySize, ByteSize.bytes(MAX_BODY_BYTES)),
    Effect.catchTags({
      EnvironmentAuthInvalidError: HttpServerRespondable.toResponse,
      EnvironmentInternalError: HttpServerRespondable.toResponse,
      EnvironmentScopeRequiredError: HttpServerRespondable.toResponse,
      SchemaError: () => Effect.succeed(HttpServerResponse.empty({ status: 400 })),
      HttpServerError: () => Effect.succeed(HttpServerResponse.empty({ status: 400 })),
    }),
    // Only the file system's own error is logged, never what was sent.
    Effect.catch((cause) =>
      Effect.logWarning("Activity request failed", { cause }).pipe(
        Effect.as(HttpServerResponse.empty({ status: 500 })),
      ),
    ),
  ),
).pipe(Layer.provide(IdeaBox.layer));
