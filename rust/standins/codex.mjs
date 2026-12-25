#!/usr/bin/env node
// Speaks `codex app-server`, as the recorded transcripts in apps/server/testkit show it.
import * as NodeCrypto from "node:crypto";
import * as NodeFS from "node:fs";
import * as NodePath from "node:path";
import { choose, lines, log, sleep, title, words } from "./script.mjs";

const args = process.argv.slice(2);
log("start", { args, cwd: process.cwd(), env: Object.keys(process.env).sort() });
if (args.includes("--version")) {
  console.log("codex-cli 0.159.0");
  process.exit(0);
}

if (args.includes("--help")) {
  // The original asks this at each start, and waits five seconds when there is no end.
  console.log("Run the app server");
  process.exit(0);
}

if (args.includes("exec")) {
  // As the real one with a model that has no Daybreak.
  if (
    args.includes("daybreak=true") &&
    args.lastIndexOf("daybreak=false") < args.indexOf("daybreak=true")
  ) {
    console.error("This model does not support Daybreak.");
    process.exit(1);
  }
  const made = await title(NodeFS.readFileSync(0, "utf8"));
  if (made === undefined) {
    console.error("The stand-in makes no title.");
    process.exit(1);
  }
  NodeFS.writeFileSync(args[args.indexOf("--output-last-message") + 1], JSON.stringify(made));
  process.exit(0);
}

if (!args.includes("app-server")) {
  // Such as `codex mcp list --json`: nothing is set up here.
  console.log("[]");
  process.exit(0);
}

const send = (message) => process.stdout.write(`${JSON.stringify(message)}\n`);
const seconds = () => Math.floor(Date.now() / 1000);
const notify = (method, params) => send({ method, params, emittedAtMs: Date.now() });
const waiting = new Map();
let nextRequest = 0;
const ask = (method, params) => {
  const id = nextRequest++;
  send({ method, id, params });
  return new Promise((resolve) => waiting.set(id, { resolve, threadId: params.threadId }));
};
const model = (id, displayName, isDefault) => ({
  id,
  model: id,
  displayName,
  description: "",
  hidden: false,
  isDefault,
  upgrade: null,
  upgradeInfo: null,
  availabilityNux: null,
  supportedReasoningEfforts: ["low", "medium", "high"].map((reasoningEffort) => ({
    reasoningEffort,
    description: "",
  })),
  defaultReasoningEffort: "medium",
  inputModalities: ["text", "image"],
  supportsPersonality: false,
  additionalSpeedTiers: [],
  serviceTiers: [],
});
const threads = new Map();
const thread = (id, params) => ({
  id,
  sessionId: id,
  extra: null,
  section: null,
  sectionEnteredAt: null,
  projectId: null,
  originator: "standin",
  daybreakEnabled: null,
  environments: [
    {
      environmentId: "local",
      cwd: params.cwd ?? process.cwd(),
      runtimeWorkspaceRoots: [params.cwd ?? process.cwd()],
    },
  ],
  forkedFromId: null,
  parentThreadId: null,
  preview: "",
  ephemeral: false,
  historyMode: "paginated",
  modelProvider: "openai",
  model: params.model ?? "gpt-6-luna",
  reasoningEffort: null,
  createdAt: seconds(),
  updatedAt: seconds(),
  recencyAt: seconds(),
  status: { type: "idle" },
  path: NodePath.join(process.cwd(), `${id}.jsonl`),
  cwd: params.cwd ?? process.cwd(),
  cliVersion: "0.159.0",
  source: "vscode",
  canAcceptDirectInput: true,
  threadSource: null,
  agentNickname: null,
  agentRole: null,
  gitInfo: null,
  name: null,
  turns: [],
});
const threadAnswer = (value, params) => ({
  thread: value,
  model: value.model,
  modelProvider: "openai",
  serviceTier: null,
  disabledPluginIds: [],
  cwd: value.cwd,
  runtimeWorkspaceRoots: [value.cwd],
  activePermissionProfile: null,
  instructionSources: [],
  approvalPolicy: params.approvalPolicy ?? "never",
  approvalsReviewer: "user",
  sandbox: { type: "dangerFullAccess" },
  reasoningEffort: null,
  multiAgentMode: "explicitRequestOnly",
});

class Turn {
  constructor(threadId, params) {
    Object.assign(this, {
      threadId,
      params,
      id: NodeCrypto.randomUUID(),
      stopped: false,
      startedAt: Date.now(),
      steers: [],
    });
  }
  scope(more) {
    return { threadId: this.threadId, turnId: this.id, ...more };
  }
  started(item) {
    notify("item/started", this.scope({ item, startedAtMs: Date.now() }));
  }
  completed(item) {
    notify("item/completed", this.scope({ item, completedAtMs: Date.now() }));
  }
  user(content, clientId = null) {
    const item = {
      type: "userMessage",
      id: NodeCrypto.randomUUID(),
      clientId,
      content: content.map((part) =>
        part.type === "text" ? { ...part, text_elements: [] } : part,
      ),
    };
    this.started(item);
    this.completed(item);
  }
  async say(pieces, wait = 15) {
    const item = {
      type: "agentMessage",
      id: `msg_${NodeCrypto.randomUUID()}`,
      text: "",
      phase: "final_answer",
      memoryCitation: null,
      delivery: null,
      questions: null,
    };
    this.started(item);
    let text = "";
    for (const delta of pieces) {
      if (this.stopped) return;
      text += delta;
      notify("item/agentMessage/delta", this.scope({ itemId: item.id, delta }));
      if (wait) await sleep(wait);
    }
    this.last = { ...item, text };
    this.completed(this.last);
  }
  sayText(text) {
    return this.say(text.match(/\S+\s*|\s+/g) ?? []);
  }
  async think(text) {
    const item = {
      type: "reasoning",
      id: `rs_${NodeCrypto.randomUUID()}`,
      summary: [],
      content: [],
    };
    this.started(item);
    notify("item/reasoning/summaryPartAdded", this.scope({ itemId: item.id, summaryIndex: 0 }));
    for (const delta of text.match(/\S+\s*/g)) {
      notify(
        "item/reasoning/summaryTextDelta",
        this.scope({ itemId: item.id, delta, summaryIndex: 0 }),
      );
      await sleep(10);
    }
    this.completed({ ...item, summary: [text] });
  }
  get asks() {
    const policy = this.params.approvalPolicy ?? "never";
    return policy === "never" ? false : policy.granular ? policy.granular.sandbox_approval : true;
  }
  async command(command, output, held) {
    const item = {
      type: "commandExecution",
      id: `exec-${NodeCrypto.randomUUID()}`,
      pluginId: null,
      scriptPath: null,
      command: `/bin/bash -lc "${command}"`,
      cwd: this.params.cwd ?? process.cwd(),
      processId: null,
      source: "agent",
      status: "inProgress",
      commandActions: [{ type: "unknown", command }],
      aggregatedOutput: null,
      exitCode: null,
      durationMs: null,
    };
    this.started(item);
    if (this.asks || held) {
      const answer = await ask(
        "item/commandExecution/requestApproval",
        this.scope({
          kind: "command",
          itemId: item.id,
          startedAtMs: Date.now(),
          environmentId: "local",
          reason: "May I run this?",
          command: item.command,
          cwd: item.cwd,
          commandActions: item.commandActions,
          proposedExecpolicyAmendment: ["/bin/bash", "-lc", command],
          availableDecisions: [
            "accept",
            {
              acceptWithExecpolicyAmendment: {
                execpolicy_amendment: ["/bin/bash", "-lc", command],
              },
            },
            "cancel",
          ],
          ...held,
        }),
      );
      log("decision", answer);
      if (this.stopped) return "stopped";
      if (
        !String(
          answer?.decision?.acceptWithExecpolicyAmendment ? "accept" : answer?.decision,
        ).startsWith("accept")
      ) {
        this.completed({ ...item, status: "declined" });
        if (answer?.decision === "cancel") this.stopped = true;
        return "denied";
      }
    }
    for (const line of output.split(/(?<=\n)/)) {
      notify("item/commandExecution/outputDelta", this.scope({ itemId: item.id, delta: line }));
      await sleep(40);
    }
    if (this.stopped) return "stopped";
    this.completed({
      ...item,
      status: "completed",
      aggregatedOutput: output,
      exitCode: 0,
      durationMs: 80,
    });
    return output;
  }
  async write(name, content) {
    const file = NodePath.join(this.params.cwd ?? process.cwd(), name);
    const item = {
      type: "fileChange",
      id: `patch-${NodeCrypto.randomUUID()}`,
      status: "inProgress",
      changes: [{ path: file, kind: { type: "add" }, diff: content }],
    };
    this.started(item);
    await sleep(60);
    NodeFS.writeFileSync(file, content);
    this.completed({ ...item, status: "completed" });
  }
  async run(text) {
    const scenario = choose(text.split("\n").at(-1));
    switch (scenario.name) {
      case "tools":
        await this.think(
          "**Looking around**\n\nI look at the folder first and then change one file.",
        );
        await this.command("ls", "README.md\nnotes.txt\n");
        await this.write("standin.txt", "one\ntwo\n");
        return this.sayText(
          "Done. I listed the folder and wrote **standin.txt**.\n\n- one\n- two\n",
        );
      case "approve": {
        const result = await this.command("npm test", "all tests passed\n");
        if (this.stopped) return;
        return this.sayText(
          result === "denied" ? "You said no, so I did not run it." : "The tests passed.",
        );
      }
      case "network": {
        const result = await this.command("curl example.com", "a page\n", {
          networkApprovalContext: { host: "example.com", protocol: "https" },
        });
        if (this.stopped) return;
        return this.sayText(result === "denied" ? "No network." : "I got the page.");
      }
      case "propose": {
        const item = { type: "plan", id: `plan_${NodeCrypto.randomUUID()}`, text: "" };
        this.started(item);
        for (const delta of ["# The plan\n\nFirst this.\n\n", "Then that.\n\n", "- done"]) {
          item.text += delta;
          notify("item/plan/delta", this.scope({ itemId: item.id, delta }));
          await sleep(500);
        }
        return this.completed(item);
      }
      case "linger": {
        // A command that goes on when its turn is stopped, as those of Codex do.
        const item = {
          type: "commandExecution",
          id: `exec-${NodeCrypto.randomUUID()}`,
          command: "npm run dev",
          cwd: this.params.cwd ?? process.cwd(),
          processId: String(1000 + terminals.size),
          source: "unifiedExecStartup",
          status: "inProgress",
          commandActions: [{ type: "unknown", command: "npm run dev" }],
          aggregatedOutput: null,
          exitCode: null,
          durationMs: null,
        };
        terminals.set(item.processId, this.threadId);
        this.started(item);
        while (!this.stopped) await sleep(20);
        return;
      }
      case "question": {
        const answer = await ask(
          "item/tool/requestUserInput",
          this.scope({
            itemId: `call_${NodeCrypto.randomUUID()}`,
            isBlocking: true,
            autoResolutionMs: null,
            questions: [
              {
                id: "color",
                header: "Color",
                question: "Which color do you want?",
                isOther: true,
                isSecret: false,
                options: [
                  { label: "Red", description: "Warm" },
                  { label: "Blue", description: "Cool" },
                ],
              },
            ],
          }),
        );
        log("answers", answer);
        if (this.stopped) return;
        return this.sayText(
          `You chose ${
            Object.values(answer?.answers ?? {})
              .flatMap((entry) => entry.answers)
              .join(", ") || "nothing"
          }.`,
        );
      }
      case "todo":
        for (const [a, b] of [
          ["inProgress", "pending"],
          ["completed", "inProgress"],
          ["completed", "completed"],
        ]) {
          notify(
            "turn/plan/updated",
            this.scope({
              explanation: null,
              plan: [
                { step: "Read the code", status: a },
                { step: "Fix the bug", status: b },
              ],
            }),
          );
          await sleep(200);
        }
        return this.sayText("Both steps are done.");
      case "slow":
        return this.say(words(40), 250);
      case "stream":
        return this.say(words(scenario.count), scenario.wait);
      case "error":
      case "limit": {
        const limit = scenario.name === "limit";
        // The real one writes it in its own time zone and without seconds.
        const [, again] = /at (.+)/.exec(text) ?? [];
        this.error = {
          message: limit
            ? again
              ? `You\u2019ve hit your usage limit. Upgrade to Pro or try again at ${again}.`
              : "You've hit your usage limit. Try again later."
            : "The stand-in fails, as asked.",
          codexErrorInfo: limit ? "usageLimitExceeded" : "internalServerError",
          additionalDetails: null,
        };
        notify("error", this.scope({ error: this.error, willRetry: false }));
        return;
      }
      case "die":
        await Promise.race([this.say(words(40), 100), sleep(600)]);
        process.stderr.write("The stand-in ends here, as asked.\n");
        process.exit(1);
      case "recall":
        return this.sayText(`I know: ${this.known.join(" | ") || "nothing"}`);
      case "forget":
        await this.sayText("Forgotten.");
        threads.delete(this.threadId);
        histories.delete(this.threadId);
        return;
      default:
        return this.sayText(`You said: ${text}`);
    }
  }
  value(status, more) {
    return {
      id: this.id,
      items: [],
      itemsView: "notLoaded",
      status,
      error: null,
      startedAt: Math.floor(this.startedAt / 1000),
      completedAt: null,
      durationMs: null,
      ...more,
    };
  }
  async start() {
    const text = (input) => input.map((part) => part.text ?? `[${part.type}]`).join("\n");
    notify("thread/status/changed", {
      threadId: this.threadId,
      status: { type: "active", activeFlags: [] },
    });
    notify("turn/started", { threadId: this.threadId, turn: this.value("inProgress") });
    this.user(this.params.input, this.params.clientUserMessageId);
    const history = histories.get(this.threadId) ?? [];
    histories.set(this.threadId, history);
    this.known = history.map((turn) => turn.text);
    history.push({ id: this.id, text: text(this.params.input) });
    await this.run(text(this.params.input));
    while (!this.stopped && this.steers.length) {
      const steer = this.steers.shift();
      this.user(steer.input, steer.clientUserMessageId);
      await this.run(text(steer.input));
    }
    turns.delete(this.threadId);
    const last = {
      totalTokens: 9223,
      inputTokens: 9203,
      cachedInputTokens: 9000,
      cacheWriteInputTokens: 0,
      outputTokens: 20,
      reasoningOutputTokens: 0,
    };
    notify(
      "thread/tokenUsage/updated",
      this.scope({
        tokenUsage: {
          total: last,
          last,
          modelContextWindow: Math.floor((windows.get(this.threadId) ?? 272_000) * 0.95),
        },
      }),
    );
    if (process.env.STANDIN_PLAN)
      notify("account/rateLimits/updated", {
        rateLimits: { limitId: "codex", primary: { ...plan.rateLimits.primary, usedPercent: 35 } },
      });
    notify("thread/status/changed", { threadId: this.threadId, status: { type: "idle" } });
    notify("turn/completed", {
      threadId: this.threadId,
      turn: this.value(this.stopped ? "interrupted" : this.error ? "failed" : "completed", {
        error: this.error ?? null,
        completedAt: seconds(),
        durationMs: Date.now() - this.startedAt,
        ...(this.last && !this.stopped ? { items: [this.last], itemsView: "summary" } : {}),
      }),
    });
  }
}
const turns = new Map();
/** The size of the context of each open conversation, which counts from its opening. */
const windows = new Map();
const closing = new Set();
const open = (id, params) => {
  if (closing.has(id))
    throw new Refused(`thread ${id} is closing; retry thread/resume after the thread is closed`);
  if (!windows.has(id)) windows.set(id, params.config?.model_context_window);
};
/** What was said in each conversation, by turn. */
const histories = new Map();
const terminals = new Map();
class Refused extends Error {}

// Signed in with ChatGPT until something else happens in a home of its own.
const email = process.env.STANDIN_EMAIL ?? "standin@example.com";
const chatgpt = { type: "chatgpt", email, planType: "pro" };
const signInFile =
  process.env.CODEX_HOME && NodePath.join(process.env.CODEX_HOME, "standin-account");
const signIn = () =>
  signInFile && NodeFS.existsSync(signInFile) ? NodeFS.readFileSync(signInFile, "utf8") : "chatgpt";
const remember = (account) => signInFile && NodeFS.writeFileSync(signInFile, account);
const logins = new Map();
// STANDIN_PLAN: an account with limits. Without it, one that reports none.
const used = Math.round(Number(process.env.STANDIN_USED ?? 0.3) * 100);
const plan = {
  rateLimits: {
    limitId: "codex",
    primary: { usedPercent: used, windowDurationMins: 300, resetsAt: 1893466800 },
    secondary: { usedPercent: 64, windowDurationMins: 10080, resetsAt: 1893812400 },
    individualLimit: { limit: "100", used: "75", remainingPercent: 25, resetsAt: 1896000000 },
    planType: "prolite",
  },
  rateLimitsByLimitId: null,
  rateLimitResetCredits: {
    availableCount: 2,
    credits: [
      { status: "available", expiresAt: 1896100000 },
      { status: "redeemed", expiresAt: 1893500000 },
      { status: "available", expiresAt: 1896000000 },
    ].map((credit, id) => ({ id: `${id}`, grantedAt: 1, resetType: "codexRateLimits", ...credit })),
  },
  accountId: "acc-1",
};
// The requests that spent a reset, one per line. The first one gets no answer with STANDIN_RESET_LOST.
const resetFile =
  process.env.CODEX_HOME && NodePath.join(process.env.CODEX_HOME, "standin-resets");
const resets = () =>
  resetFile && NodeFS.existsSync(resetFile)
    ? NodeFS.readFileSync(resetFile, "utf8").trim().split("\n")
    : [];
if (resets().length) {
  plan.rateLimits.primary.usedPercent = plan.rateLimits.secondary.usedPercent = 0;
  plan.rateLimitResetCredits.availableCount = Math.max(0, 2 - resets().length);
  plan.rateLimitResetCredits.credits.splice(resets().length > 1 ? 0 : 2);
}

const methods = {
  initialize: () => ({
    userAgent: "standin/0.159.0 (Linux; x86_64)",
    codexHome: process.env.CODEX_HOME ?? NodePath.join(process.cwd(), ".codex"),
    platformFamily: "unix",
    platformOs: "linux",
  }),
  "config/read": () => ({ config: {}, origins: {} }),
  "account/read": () => ({
    account: { chatgpt, apiKey: { type: "apiKey" }, out: null }[signIn()],
    requiresOpenaiAuth: true,
  }),
  "feedback/upload": ({ threadId, reason }) => {
    if (reason === "fail") throw new Refused("the report was not taken");
    return { threadId };
  },
  "account/logout": () => {
    remember("out");
    return {};
  },
  // The key "sk-good" is taken. A device code is refused with STANDIN_NO_DEVICE_CODE.
  "account/login/start": ({ type, apiKey }) => {
    if (type === "apiKey") {
      if (apiKey !== "sk-good") throw new Refused(`This key is wrong: ${apiKey}`);
      remember("apiKey");
      return { type };
    }
    if (type === "chatgptDeviceCode" && process.env.STANDIN_NO_DEVICE_CODE)
      throw new Refused("device code login is not enabled for this server");
    const loginId = NodeCrypto.randomUUID();
    logins.set(
      loginId,
      setTimeout(() => {
        remember("chatgpt");
        notify("account/login/completed", { loginId, success: true, error: null });
      }, 1500),
    );
    return type === "chatgpt"
      ? { type, loginId, authUrl: "https://auth.openai.com/oauth/authorize?standin=1" }
      : {
          type,
          loginId,
          verificationUrl: "https://auth.openai.com/codex/device",
          userCode: "ABCD-1234",
        };
  },
  "account/login/cancel": ({ loginId }) => {
    clearTimeout(logins.get(loginId));
    return { status: "canceled" };
  },
  "account/rateLimitResetCredit/consume": ({ idempotencyKey }) => {
    const known = resets();
    log("reset", { idempotencyKey });
    if (known.includes(idempotencyKey)) return { outcome: "alreadyRedeemed" };
    if (known.length >= 2) return { outcome: "noCredit" };
    if (resetFile) {
      NodeFS.mkdirSync(NodePath.dirname(resetFile), { recursive: true });
      NodeFS.appendFileSync(resetFile, `${idempotencyKey}\n`);
    }
    if (!known.length && process.env.STANDIN_RESET_LOST) process.exit(1);
    return { outcome: "reset" };
  },
  "account/rateLimits/read": () =>
    process.env.STANDIN_PLAN
      ? plan
      : {
          rateLimits: {
            limitId: "codex",
            limitName: null,
            primary: null,
            secondary: null,
            credits: null,
            planType: "pro",
            rateLimitReachedType: null,
          },
          rateLimitsByLimitId: null,
        },
  "model/list": () => ({
    data: [model("gpt-6-luna", "GPT-6 Luna", true), model("gpt-6-sol", "GPT-6 Sol", false)],
    nextCursor: null,
  }),
  "skills/list": () => ({ data: [] }),
  "mcpServerStatus/list": () => ({ data: [], nextCursor: null }),
  "thread/start": (params) => {
    const value = thread(NodeCrypto.randomUUID(), params);
    threads.set(value.id, value);
    open(value.id, params);
    setImmediate(() => notify("thread/started", { thread: value }));
    return threadAnswer(value, params);
  },
  "thread/unsubscribe": ({ threadId }) => {
    if (!windows.has(threadId)) return { status: "notLoaded" };
    closing.add(threadId);
    setTimeout(() => {
      closing.delete(threadId);
      windows.delete(threadId);
      notify("thread/closed", { threadId });
    }, 300);
    return { status: "unsubscribed" };
  },
  "thread/fork": (params) => {
    const history = histories.get(params.threadId);
    if (!history) throw new Refused(`no rollout found for thread id ${params.threadId}`);
    const last = history.findIndex(({ id }) => id === params.lastTurnId);
    if (params.lastTurnId && last === -1)
      throw new Refused(`turn ${params.lastTurnId} was not found in thread ${params.threadId}`);
    const value = {
      ...thread(NodeCrypto.randomUUID(), params),
      forkedFromId: params.threadId,
    };
    threads.set(value.id, value);
    open(value.id, params);
    histories.set(value.id, params.lastTurnId ? history.slice(0, last + 1) : [...history]);
    setImmediate(() => notify("thread/started", { thread: value }));
    return threadAnswer(value, params);
  },
  "thread/resume": (params) => {
    open(params.threadId, params);
    const value = threads.get(params.threadId) ?? thread(params.threadId, params);
    threads.set(value.id, value);
    return threadAnswer(value, params);
  },
  "thread/inject_items": ({ threadId, items }) => {
    const said = items.map((item) => item.content?.[0]?.text ?? "").join("\n");
    histories.set(threadId, [...(histories.get(threadId) ?? []), { id: "told", text: said }]);
    return {};
  },
  "thread/name/set": (params) => {
    setImmediate(() =>
      notify("thread/name/updated", { threadId: params.threadId, threadName: params.name }),
    );
    return {};
  },
  "turn/start": (params) => {
    if (
      /\brefuse\b/.test(
        params.input
          .map((part) => part.text ?? "")
          .join("\n")
          .split("\n")
          .at(-1),
      )
    )
      throw new Refused("The stand-in does not take this turn.");
    const turn = new Turn(params.threadId, params);
    turns.set(params.threadId, turn);
    setImmediate(() => void turn.start());
    return { turn: { ...turn.value("inProgress"), startedAt: null } };
  },
  "turn/steer": (params) => {
    // "deaf": taken, but never read before the turn ends.
    if (!/\bdeaf\b/.test(params.input.at(-1).text ?? ""))
      turns.get(params.threadId)?.steers.push(params);
    return { turnId: params.expectedTurnId };
  },
  "turn/interrupt": (params) => {
    const turn = turns.get(params.threadId);
    if (turn) turn.stopped = true;
    for (const [id, { resolve, threadId }] of waiting) {
      if (threadId !== params.threadId) continue;
      waiting.delete(id);
      resolve(undefined);
    }
    return {};
  },
  "thread/backgroundTerminals/terminate": ({ processId }) => ({
    terminated: terminals.delete(processId),
  }),
  "thread/backgroundTerminals/list": () => ({
    data: [...terminals.keys()].map((processId) => ({ processId })),
    nextCursor: null,
  }),
};

lines(
  process.stdin,
  (message) => {
    log("in", message);
    if (message.method === undefined) {
      waiting.get(message.id)?.resolve(message.result ?? { error: message.error });
      waiting.delete(message.id);
      notify("serverRequest/resolved", { threadId: [...turns.keys()][0], requestId: message.id });
    } else if (message.id !== undefined) {
      const method = methods[message.method];
      if (!method)
        return send({
          id: message.id,
          error: { code: -32601, message: `The stand-in does not know ${message.method}` },
        });
      try {
        send({ id: message.id, result: method(message.params ?? {}) });
      } catch (error) {
        if (!(error instanceof Refused)) throw error;
        send({ id: message.id, error: { code: -32600, message: error.message } });
      }
    }
  },
  () => process.exit(0),
);
