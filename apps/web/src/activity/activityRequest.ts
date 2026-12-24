import {
  ACTIVITY_PATH,
  ActivityEvents,
  type ActivityRequest,
  type Idea,
  Ideas,
} from "@t3tools/shared/activityLog";
import * as Schema from "effect/Schema";

import { resolvePrimaryEnvironmentHttpUrl } from "../environments/primary";
import { readDesktopPrimaryBearerToken } from "../environments/primary/desktopAuth";

const decodeIdeas = Schema.decodeUnknownPromise(Ideas);
const decodeEvents = Schema.decodeUnknownPromise(ActivityEvents);

/** Always the server on this computer, so nothing here can reach another machine. */
export async function requestActivity(request: ActivityRequest): Promise<unknown> {
  // Electron's page has another origin than the server, so it sends a token instead of the cookie.
  const token = await readDesktopPrimaryBearerToken();
  const response = await fetch(resolvePrimaryEnvironmentHttpUrl(ACTIVITY_PATH), {
    method: "POST",
    headers: {
      "content-type": "application/json",
      ...(token === null ? {} : { authorization: `Bearer ${token}` }),
    },
    body: JSON.stringify(request),
    // The last events are sent while the window closes.
    keepalive: request.op === "log",
  });
  if (!response.ok) throw new Error(`The server answered ${response.status}.`);
  return response.json();
}

export const requestIdeas = async (
  request: Extract<ActivityRequest, { op: `idea${string}` }>,
): Promise<ReadonlyArray<Idea>> => (await decodeIdeas(await requestActivity(request))).ideas;

export const readActivity = async (since: Date) =>
  (await decodeEvents(await requestActivity({ op: "read", since: since.toISOString() }))).events;
