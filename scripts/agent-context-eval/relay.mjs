import { spawn } from 'node:child_process';
import { createConnection, createServer } from 'node:net';

const sockets = new Set();
const listener = createServer((client) => {
  const upstream = createConnection('/relay.sock');
  sockets.add(client);
  client.on('error', (error) => {
    console.error(`Relay client error: ${error.message}`);
    upstream.destroy();
  });
  upstream.on('error', (error) => {
    console.error(`Relay socket error: ${error.message}`);
    client.destroy();
  });
  client.on('close', () => {
    sockets.delete(client);
    upstream.destroy();
  });
  upstream.on('close', () => {
    if (!client.writableEnded) client.end();
  });
  client.pipe(upstream).pipe(client);
});

listener.listen(Number(process.argv[2]), '127.0.0.1', () => {
  const [command, ...args] = process.argv.slice(3);
  const child = spawn(command, args, { stdio: 'inherit' });
  child.on('error', (error) => {
    console.error(error.message);
    finish(1);
  });
  child.on('exit', (code) => finish(code ?? 1));
});

function finish(code) {
  process.exitCode = code;
  listener.close();
  for (const socket of sockets) socket.destroy();
}
