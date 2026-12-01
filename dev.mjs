import { spawn } from "node:child_process";

const processes = [
  spawn("npm", ["run", "watch:css"], { stdio: "inherit" }),
  spawn("cargo", ["watch", "-w", "src", "-w", "Cargo.toml", "-x", "run"], { stdio: "inherit" }),
];

let stopping = false;

function stop(exitCode = 0) {
  if (stopping) return;
  stopping = true;
  process.exitCode = exitCode;
  for (const child of processes) {
    if (child.exitCode === null) child.kill("SIGINT");
  }
}

for (const child of processes) {
  child.on("error", (error) => {
    console.error(error.message);
    stop(1);
  });
  child.on("exit", (code) => {
    if (!stopping) stop(code ?? 1);
  });
}

process.on("SIGINT", () => stop(130));
process.on("SIGTERM", () => stop(143));
