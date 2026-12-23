#!/usr/bin/env node
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

import { TEST_CATALOG, runCase } from "./src/cases.mjs";
import { startTestDaemon } from "./src/daemon.mjs";
import { DriverProcess } from "./src/driver.mjs";
import { formatTextReport } from "./src/report.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const repoRoot = resolve(here, "../..");

function parseArgs(argv) {
  const args = {
    command: argv[0] ?? "help",
    driver: undefined,
    transport: undefined,
    filter: undefined,
    format: "text",
  };
  for (let i = 1; i < argv.length; i += 1) {
    const flag = argv[i];
    if (flag === "--driver") args.driver = argv[++i];
    else if (flag === "--transport") args.transport = argv[++i];
    else if (flag === "--filter") args.filter = argv[++i];
    else if (flag === "--format") args.format = argv[++i];
    else if (flag === "--help" || flag === "-h") args.command = "help";
    else throw new Error(`Unknown argument: ${flag}`);
  }
  return args;
}

function printUsage() {
  console.log(`Usage:
  node sdks/conformance/runner.mjs list
  node sdks/conformance/runner.mjs run --driver "<command>" [--transport ipc|http] [--filter <substr>] [--format text|json]`);
}

async function probeCapabilities(driverCmd) {
  const driver = new DriverProcess(driverCmd);
  try {
    return await driver.call({ op: "capabilities" });
  } finally {
    await driver.teardown();
  }
}

async function main() {
  const args = parseArgs(process.argv.slice(2));
  if (args.command === "help") {
    printUsage();
    return;
  }
  if (args.command === "list") {
    for (const meta of TEST_CATALOG) {
      console.log(`${meta.id}\t[${meta.transports.join(",")}]\t${meta.title}`);
    }
    return;
  }
  if (args.command !== "run" || !args.driver) {
    printUsage();
    process.exitCode = 2;
    return;
  }

  const capabilities = await probeCapabilities(args.driver);
  const declaredTransports = Array.isArray(capabilities.transports) ? capabilities.transports : [];
  const transports = args.transport ? [args.transport] : declaredTransports;
  if (transports.length === 0) {
    throw new Error("Driver declared no transports.");
  }

  const daemon = await startTestDaemon(repoRoot);
  const cleanupDaemon = async () => {
    await daemon.stop().catch(() => {});
  };
  process.once("SIGINT", () => {
    cleanupDaemon().finally(() => process.exit(130));
  });
  process.once("SIGTERM", () => {
    cleanupDaemon().finally(() => process.exit(143));
  });

  let anyFailed = false;
  const reports = [];
  try {
    for (const transport of transports) {
      if (!declaredTransports.includes(transport)) {
        throw new Error(
          `Driver "${capabilities.name}" does not declare transport "${transport}" (declared: ${declaredTransports.join(", ")})`,
        );
      }
      const suiteStart = Date.now();
      const results = [];
      for (const meta of TEST_CATALOG) {
        if (args.filter && !meta.id.includes(args.filter) && !meta.title.includes(args.filter)) {
          continue;
        }
        if (!meta.transports.includes(transport)) {
          results.push({
            id: meta.id,
            title: meta.title,
            outcome: "skip",
            duration_ms: 0,
            detail: `not applicable to transport "${transport}"`,
          });
          continue;
        }
        if (meta.requiredFeature && capabilities.features?.[meta.requiredFeature] === false) {
          results.push({
            id: meta.id,
            title: meta.title,
            outcome: "skip",
            duration_ms: 0,
            detail: `driver does not declare feature "${meta.requiredFeature}"`,
          });
          continue;
        }

        const started = Date.now();
        try {
          await runCase(meta.id, transport, daemon, args.driver);
          results.push({
            id: meta.id,
            title: meta.title,
            outcome: "pass",
            duration_ms: Date.now() - started,
          });
        } catch (error) {
          anyFailed = true;
          results.push({
            id: meta.id,
            title: meta.title,
            outcome: "fail",
            duration_ms: Date.now() - started,
            detail: error instanceof Error ? error.message : String(error),
          });
        }
      }
      const report = {
        driver: capabilities,
        transport,
        passed: results.filter((r) => r.outcome === "pass").length,
        failed: results.filter((r) => r.outcome === "fail").length,
        skipped: results.filter((r) => r.outcome === "skip").length,
        total: results.length,
        duration_ms: Date.now() - suiteStart,
        results,
      };
      reports.push(report);
    }
  } finally {
    await cleanupDaemon();
  }

  if (args.format === "json") {
    console.log(JSON.stringify(reports.length === 1 ? reports[0] : reports, null, 2));
  } else {
    for (const report of reports) {
      console.log(formatTextReport(report));
      console.log("");
    }
  }

  if (anyFailed) {
    process.exitCode = 1;
  }
}

main().catch((error) => {
  console.error(error instanceof Error ? error.stack ?? error.message : String(error));
  process.exit(1);
});
