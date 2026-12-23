import {
  SHELL_COMMAND_PATH,
  SHELL_COMMAND_TIMEOUT_MINUTES,
  type ShellCommandRequest,
  ShellCommandResult,
} from "@t3tools/shared/shellCommand";
import * as Effect from "effect/Effect";
import { HttpClient, HttpClientRequest, HttpClientResponse } from "effect/http";

import * as RemoteEnvironmentAuthorization from "../authorization/service.ts";
import type { PreparedConnection } from "../connection/model.ts";
import * as ManagedRelay from "../relay/managedRelay.ts";
import { executeAuthenticatedEnvironmentHttpRequest } from "./environmentHttpAuth.ts";

/** Runs a command in a folder on the environment. Interrupting the effect stops the command. */
export const runEnvironmentShellCommand = Effect.fn("clientRuntime.state.runShellCommand")(
  function* (prepared: PreparedConnection, payload: ShellCommandRequest) {
    // The route is outside the shared API contract, which the phone app pins, so its address
    // comes from an endpoint that is in it.
    let url = prepared.httpBaseUrl;
    return yield* executeAuthenticatedEnvironmentHttpRequest({
      group: "metadata",
      prepared,
      signer: yield* Effect.serviceOption(ManagedRelay.ManagedRelayDpopSigner),
      remoteAuthorization: yield* Effect.serviceOption(
        RemoteEnvironmentAuthorization.RemoteEnvironmentAuthorization,
      ),
      method: "POST",
      url: (urls) => {
        url = new URL(SHELL_COMMAND_PATH, urls.descriptor()).toString();
        return url;
      },
      timeoutMs: (SHELL_COMMAND_TIMEOUT_MINUTES + 1) * 60_000,
      requestInit: { redirect: "error" },
      request: ({ headers }) =>
        HttpClientRequest.post(url, { headers: { ...headers } }).pipe(
          HttpClientRequest.bodyJson(payload),
          Effect.flatMap(HttpClient.execute),
          Effect.flatMap(HttpClientResponse.filterStatusOk),
          Effect.flatMap(HttpClientResponse.schemaBodyJson(ShellCommandResult)),
        ),
    });
  },
);
