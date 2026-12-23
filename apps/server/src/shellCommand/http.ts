import * as NodeUtil from "node:util";

import { AuthTerminalOperateScope } from "@t3tools/contracts";
import * as HostProcess from "@t3tools/shared/HostProcess";
import {
  limitShellOutput,
  SHELL_COMMAND_PATH,
  SHELL_COMMAND_TIMEOUT_MINUTES,
  ShellCommandRequest,
  type ShellCommandResult,
} from "@t3tools/shared/shellCommand";
import { windowsPowerShellPath } from "@t3tools/shared/windowsSystem";
import * as Effect from "effect/Effect";
import * as Layer from "effect/Layer";
import {
  HttpRouter,
  HttpServerRequest,
  HttpServerRespondable,
  HttpServerResponse,
} from "effect/http";

import { authenticateRawRouteWithScope } from "../http.ts";
import * as ProcessRunner from "../processRunner.ts";
import { shouldExcludeTerminalEnvKey } from "../terminal/Manager.ts";

const MAX_OUTPUT_BYTES = 4 * 1024 * 1024;

// PowerShell's own exit code only says whether the last statement failed.
const powerShellScript = (command: string) =>
  `[Console]::OutputEncoding = $OutputEncoding = [System.Text.UTF8Encoding]::new()
$ProgressPreference = 'SilentlyContinue'
${command}
if (-not $?) { if ($LASTEXITCODE) { exit $LASTEXITCODE }; exit 1 }`;

export const runShellCommand = Effect.fn("shellCommand.run")(function* (
  request: ShellCommandRequest,
) {
  const runner = yield* ProcessRunner.ProcessRunner;
  const hostEnv = yield* HostProcess.Environment;
  const shell = (yield* HostProcess.isWindows)
    ? {
        command: windowsPowerShellPath(hostEnv),
        args: [
          "-NoLogo",
          "-NoProfile",
          "-NonInteractive",
          "-Command",
          powerShellScript(request.command),
        ],
      }
    : { command: hostEnv.SHELL || "/bin/sh", args: ["-c", request.command] };
  const unset = Object.fromEntries(
    Object.keys(hostEnv)
      .filter(shouldExcludeTerminalEnvKey)
      .map((key) => [key, undefined]),
  );
  const result = yield* runner.run({
    ...shell,
    cwd: request.cwd,
    env: { ...unset, NO_COLOR: "1" },
    stdin: "",
    timeout: `${SHELL_COMMAND_TIMEOUT_MINUTES} minutes`,
    timeoutBehavior: "timedOutResult",
    maxOutputBytes: MAX_OUTPUT_BYTES,
    outputMode: "truncate",
  });
  const output = [result.stdout, result.stderr]
    .map((text) => NodeUtil.stripVTControlCharacters(text).replaceAll("\r\n", "\n").trimEnd())
    .filter((text) => text !== "")
    .join("\n");
  return {
    output: limitShellOutput(output),
    exitCode: result.timedOut ? null : (result.code ?? 1),
  } satisfies ShellCommandResult;
});

/** Runs one command for the message box's `!`. The command stops when the request is dropped. */
export const routeLayer = HttpRouter.add(
  "POST",
  SHELL_COMMAND_PATH,
  Effect.gen(function* () {
    yield* authenticateRawRouteWithScope(AuthTerminalOperateScope);
    const request = yield* HttpServerRequest.schemaBodyJson(ShellCommandRequest);
    return HttpServerResponse.jsonUnsafe(yield* runShellCommand(request));
  }).pipe(
    Effect.catchTags({
      EnvironmentAuthInvalidError: HttpServerRespondable.toResponse,
      EnvironmentInternalError: HttpServerRespondable.toResponse,
      EnvironmentScopeRequiredError: HttpServerRespondable.toResponse,
      SchemaError: () => Effect.succeed(HttpServerResponse.empty({ status: 400 })),
      HttpServerError: () => Effect.succeed(HttpServerResponse.empty({ status: 400 })),
    }),
    Effect.catch((cause) =>
      Effect.logWarning("Shell command could not run", { cause }).pipe(
        Effect.as(HttpServerResponse.empty({ status: 500 })),
      ),
    ),
  ),
).pipe(Layer.provide(ProcessRunner.layer));
