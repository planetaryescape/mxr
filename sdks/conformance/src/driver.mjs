import { spawn } from "node:child_process";
import { createInterface } from "node:readline";

const DEFAULT_OP_TIMEOUT_MS = 30_000;

export class DriverProcess {
  constructor(commandLine, options = {}) {
    this.commandLine = commandLine;
    this.child = spawn("sh", ["-c", commandLine], {
      cwd: options.cwd ?? process.cwd(),
      env: { ...process.env, ...(options.env ?? {}) },
      stdio: ["pipe", "pipe", "pipe"],
    });
    this.stderrLines = [];
    this.child.stderr?.on("data", (chunk) => {
      for (const line of chunk.toString("utf8").split("\n")) {
        if (!line) continue;
        this.stderrLines.push(line);
        if (this.stderrLines.length > 80) this.stderrLines.shift();
      }
    });
    this.closed = false;
    this.lines = [];
    this.waiters = [];

    const rl = createInterface({ input: this.child.stdout, crlfDelay: Infinity });
    rl.on("line", (line) => {
      const waiter = this.waiters.shift();
      if (waiter) waiter.resolve(line);
      else this.lines.push(line);
    });
    const onClose = () => {
      this.closed = true;
      while (this.waiters.length > 0) {
        this.waiters.shift()?.reject(
          new Error(
            `driver stdout closed unexpectedly (${this.commandLine}). stderr:\n${this.stderrLines.join("\n")}`,
          ),
        );
      }
    };
    rl.on("close", onClose);
    this.child.on("exit", onClose);
  }

  async nextLine(timeoutMs) {
    if (this.lines.length > 0) {
      return this.lines.shift();
    }
    if (this.closed) {
      throw new Error(`driver closed before replying. stderr:\n${this.stderrLines.join("\n")}`);
    }
    return await new Promise((resolve, reject) => {
      const waiter = {
        resolve: (line) => {
          clearTimeout(timer);
          resolve(line);
        },
        reject: (err) => {
          clearTimeout(timer);
          reject(err);
        },
      };
      const timer = setTimeout(() => {
        const idx = this.waiters.indexOf(waiter);
        if (idx >= 0) this.waiters.splice(idx, 1);
        reject(
          new Error(
            `driver timed out after ${timeoutMs}ms. stderr:\n${this.stderrLines.join("\n")}`,
          ),
        );
      }, timeoutMs);
      this.waiters.push(waiter);
    });
  }

  async send(request, timeoutMs = DEFAULT_OP_TIMEOUT_MS) {
    const payload = `${JSON.stringify(request)}\n`;
    await new Promise((resolve, reject) => {
      this.child.stdin.write(payload, (error) => (error ? reject(error) : resolve()));
    });
    const raw = await this.nextLine(timeoutMs);
    let parsed;
    try {
      parsed = JSON.parse(raw);
    } catch (error) {
      throw new Error(`driver returned invalid JSON for ${request.op}: ${raw} (${error})`);
    }
    return parsed;
  }

  async call(request, timeoutMs = DEFAULT_OP_TIMEOUT_MS) {
    const response = await this.send(request, timeoutMs);
    if (!response.ok) {
      const err = new Error(
        `driver ${request.op} failed (${response.error_code ?? "unknown"}): ${response.error ?? "no message"}`,
      );
      err.errorCode = response.error_code ?? "unknown";
      err.driverResponse = response;
      throw err;
    }
    return response.result;
  }

  async teardown() {
    if (!this.closed) {
      await this.send({ op: "teardown" }, 5_000).catch(() => {});
    }
    if (!this.child.killed) {
      this.child.kill("SIGTERM");
    }
    await new Promise((resolve) => {
      const timer = setTimeout(() => {
        this.child.kill("SIGKILL");
        resolve();
      }, 1_500);
      this.child.once("exit", () => {
        clearTimeout(timer);
        resolve();
      });
    });
  }
}
