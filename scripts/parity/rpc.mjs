import { spawn } from "node:child_process";
import { createInterface } from "node:readline";

export function startProcess(command, args, env) {
  const proc = spawn(command, args, { env, stdio: ["pipe", "pipe", "pipe"] });
  const pending = new Map();
  let nextId = 1;
  let stderr = "";
  let exit = null;
  const exited = new Promise((resolve) =>
    proc.on("exit", (code, signal) => {
      exit = { code, signal };
      for (const { reject } of pending.values())
        reject(new Error(`process exited (${code ?? signal})`));
      pending.clear();
      resolve(exit);
    }),
  );
  proc.stderr.on("data", (d) => (stderr += d));
  proc.stdin.on("error", () => {});
  createInterface({ input: proc.stdout }).on("line", (line) => {
    let message;
    try {
      message = JSON.parse(line);
    } catch {
      return;
    }
    const waiter = pending.get(message.id);
    if (waiter) {
      pending.delete(message.id);
      waiter.resolve(message);
    }
  });
  return {
    proc,
    exited,
    stderr: () => stderr,
    exit: () => exit,
    request(method, params, timeoutMs = 20000) {
      const id = nextId++;
      return new Promise((resolve, reject) => {
        const timer = setTimeout(() => {
          pending.delete(id);
          reject(new Error(`timeout waiting for ${method}`));
        }, timeoutMs);
        pending.set(id, {
          resolve: (m) => (clearTimeout(timer), resolve(m)),
          reject: (e) => (clearTimeout(timer), reject(e)),
        });
        proc.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", id, method, params })}\n`);
      });
    },
    notify(method, params) {
      proc.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", method, params })}\n`);
    },
    async stop() {
      proc.stdin.end();
      const timer = setTimeout(() => proc.kill("SIGKILL"), 3000);
      await exited;
      clearTimeout(timer);
    },
  };
}
