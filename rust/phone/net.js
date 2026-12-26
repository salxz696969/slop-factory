// The connection to the server: requests and streams over one WebSocket, which is made again when it breaks.
const WINDOW = 4;
/** A socket that says nothing for so long after a question is dead, as after the phone slept. */
const SILENT = 4000;
/** An answer within the first is a strong connection, one after the second a bad one. In milliseconds. */
const STRONG = 300;
const BAD = 1000;

/** What an error of the server says. */
export function reason(cause) {
  const first = Array.isArray(cause) ? cause[0] : cause;
  const words = [first?.error?.message, first?.error?.detail, first?.defect?.message, first?.defect];
  return words.find((text) => typeof text === "string" && text.trim()) ?? "The server could not answer.";
}

export const LOST = "The connection was lost.";

export class Net {
  /** `up` runs with each new connection, `down` when it is lost, `out` when this phone is signed out. */
  constructor({ up, down, out }) {
    Object.assign(this, { up, down, out });
    this.open = new Map();
    this.next = 0;
    this.tries = 0;
    this.connected = false;
  }

  start() {
    this.generation = (this.generation ?? 0) + 1;
    clearTimeout(this.timer);
    this.drop();
    const base = location.origin.replace(/^http/, "ws");
    const socket = new WebSocket(`${base}/ws?orchestrationProtocol=2&frameParts=1&ackWindow=${WINDOW}`);
    this.socket = socket;
    this.parts = "";
    this.asked = [];
    this.took = [];
    socket.onopen = () => {
      clearTimeout(this.timer);
      this.connected = true;
      this.tries = 0;
      this.heard = Date.now();
      // Before the threads are asked for, so that it does not wait behind them.
      this.ping();
      this.up();
    };
    socket.onmessage = ({ data }) => this.take(data);
    socket.onclose = () => this.socket === socket && this.lost();
    // A phone without a network can wait for minutes before it gives up.
    this.timer = setTimeout(() => !this.connected && this.lost(), 10_000);
  }

  /** Forgets the socket without waiting for its end. */
  drop() {
    clearTimeout(this.silence);
    const socket = this.socket;
    this.socket = undefined;
    this.connected = false;
    if (socket) {
      socket.onopen = socket.onmessage = socket.onclose = null;
      socket.close();
    }
    const open = [...this.open.values()];
    this.open.clear();
    for (const { fail } of open) fail?.(new Error(LOST));
  }

  async lost() {
    const generation = this.generation;
    clearTimeout(this.timer);
    this.drop();
    this.down();
    const wait = Math.min(5000, 250 * 2 ** this.tries++);
    // The socket does not say why it was refused, so this asks.
    const session = await fetch("/api/auth/session", { cache: "no-store", signal: AbortSignal.timeout(5000) })
      .then((answer) => answer.json())
      .catch(() => undefined);
    if (generation !== this.generation) return;
    if (session?.authenticated === false) return this.out();
    this.timer = setTimeout(() => this.start(), wait);
  }

  /** The page came back to the screen, or the phone back to a network. */
  wake() {
    if (!this.socket || !this.connected) {
      this.tries = 0;
      return this.start();
    }
    // What was asked before the phone slept says nothing about the connection now.
    this.asked = [];
    this.ping();
  }

  /** How good the connection is: "strong", "weak" or "bad". One slow answer alone does not count. */
  strength() {
    if (!this.connected) return "bad";
    const waits = this.asked.length ? Date.now() - this.asked[0] : 0;
    const time = Math.max(this.took.length ? Math.min(...this.took) : STRONG, waits);
    return time < STRONG ? "strong" : time < BAD ? "weak" : "bad";
  }

  ping() {
    if (!this.connected) return;
    const asked = Date.now();
    this.asked.push(asked);
    this.put({ _tag: "Ping" });
    clearTimeout(this.silence);
    this.silence = setTimeout(() => this.connected && this.heard < asked && this.lost(), SILENT);
  }

  put(frame) {
    if (this.connected) this.socket.send(JSON.stringify(frame));
  }

  take(data) {
    this.heard = Date.now();
    if (data[0] === "\u001e") return void (this.parts += data.slice(1));
    const message = JSON.parse(this.parts + data);
    this.parts = "";
    for (const frame of Array.isArray(message) ? message : [message]) this.frame(frame);
  }

  frame(frame) {
    if (frame._tag === "Pong") {
      const asked = this.asked.shift();
      if (asked !== undefined) this.took = [...this.took, Date.now() - asked].slice(-2);
      return;
    }
    const id = String(frame.requestId);
    const request = this.open.get(id);
    if (!request) return;
    if (frame._tag === "Chunk") {
      if (++request.chunks % WINDOW === 0) this.put({ _tag: "Ack", requestId: frame.requestId });
      for (const value of frame.values) {
        try {
          request.each?.(value);
        } catch (error) {
          console.error(error);
        }
      }
    } else if (frame._tag === "Exit") {
      this.open.delete(id);
      if (frame.exit._tag === "Success") request.done?.(frame.exit.value);
      else request.fail?.(new Error(reason(frame.exit.cause)));
    }
  }

  send(tag, payload, more) {
    const id = this.next++;
    this.open.set(String(id), { chunks: 0, ...more });
    this.put({ _tag: "Request", id, tag, payload, headers: [] });
    return id;
  }

  ask(tag, payload) {
    if (!this.connected) return Promise.reject(new Error("Not connected to your laptop."));
    return new Promise((done, fail) => this.send(tag, payload, { done, fail }));
  }

  /** Gives a function that ends the stream. */
  follow(tag, payload, each, fail) {
    if (!this.connected) return () => {};
    const id = this.send(tag, payload, { each, fail });
    return () => this.open.delete(String(id)) && this.put({ _tag: "Interrupt", requestId: id });
  }
}
