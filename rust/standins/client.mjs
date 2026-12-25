// Speaks the WebSocket protocol of the servers.
export async function connect(port, token) {
  const socket = new WebSocket(
    `ws://127.0.0.1:${port}/ws?orchestrationProtocol=2&frameParts=1&ackWindow=4`,
    {
      // A whole cookie works too, such as the one a pairing link gives.
      headers: token.startsWith("t3_session")
        ? { cookie: token }
        : { authorization: `Bearer ${token}` },
    },
  );
  const requests = new Map();
  let parts = "";
  let next = 0;
  socket.onmessage = ({ data }) => {
    if (data[0] === "\u001e") return void (parts += data.slice(1));
    const message = JSON.parse(parts + data);
    parts = "";
    for (const frame of Array.isArray(message) ? message : [message]) {
      const request = requests.get(String(frame.requestId));
      if (frame._tag === "Chunk") {
        for (const value of frame.values) request?.onValue?.(value);
        // Streams that are limited by their size want an answer to every part.
        if (++request.chunks % 4 === 0 || request.tag === "terminal.attach")
          socket.send(JSON.stringify({ _tag: "Ack", requestId: frame.requestId }));
      } else if (frame._tag === "Exit") {
        requests.delete(String(frame.requestId));
        if (frame.exit._tag === "Success") request?.resolve(frame.exit.value);
        else request?.reject(new Error(JSON.stringify(frame.exit.cause).slice(0, 1500)));
      }
    }
  };
  await new Promise((resolve, reject) => {
    socket.onopen = resolve;
    socket.onerror = () => reject(new Error("no connection"));
  });
  return {
    close: () => socket.close(),
    call: (tag, payload, onValue) =>
      new Promise((resolve, reject) => {
        const id = next++;
        requests.set(String(id), { tag, resolve, reject, onValue, chunks: 0 });
        socket.send(JSON.stringify({ _tag: "Request", id, tag, payload, headers: [] }));
      }),
  };
}
