// A SOCKS5 proxy without a password, for tests. It says where it was asked to connect.

import { connect, createServer } from "node:net";

const REFUSED = Buffer.from([5, 1, 0, 1, 0, 0, 0, 0, 0, 0]);
const CONNECTED = Buffer.from([5, 0, 0, 1, 0, 0, 0, 0, 0, 0]);

/** The place a request asks for, or null when it is not a connection by address or name. */
export function target(request) {
  if (request[0] !== 5 || request[1] !== 1) return null;
  const [host, end] = request[3] === 1 ? [request.subarray(4, 8).join("."), 8]
    : request[3] === 3 ? [request.toString("latin1", 5, 5 + request[4]), 5 + request[4]] : [];
  return host ? { host, port: request.readUInt16BE(end) } : null;
}

const next = (socket) => new Promise((done, failed) => {
  socket.once("data", done).once("error", failed).once("close", () => failed(new Error("closed")));
});

export async function startProxy() {
  const open = new Set();
  const proxy = {
    port: 0,
    /** Such as "127.0.0.1:6881". */
    asked: [],
    stop() {
      server.close();
      for (const socket of open) socket.destroy();
    },
  };
  const remember = (socket) => {
    open.add(socket);
    socket.on("error", () => {}).on("close", () => open.delete(socket));
    return socket;
  };
  const server = createServer(async (client) => {
    remember(client);
    try {
      await next(client);
      client.write(Buffer.from([5, 0]));
      const place = target(await next(client));
      if (!place) return client.end(REFUSED);
      proxy.asked.push(`${place.host}:${place.port}`);
      client.pause();
      const far = remember(connect(place.port, place.host));
      far.once("connect", () => {
        client.write(CONNECTED);
        client.pipe(far).pipe(client);
      });
      far.once("error", () => client.end(REFUSED));
      far.once("close", () => client.destroy());
      client.once("close", () => far.destroy());
    } catch {
      client.destroy();
    }
    return undefined;
  });
  await new Promise((done) => server.listen(0, "127.0.0.1", done));
  proxy.port = server.address().port;
  return proxy;
}
