export function formatTextReport(report) {
  const lines = [];
  lines.push(
    `SDK Conformance: ${report.driver.name} (${report.driver.language}, transport=${report.transport})`,
  );
  lines.push(
    `Summary: ${report.passed} passed, ${report.failed} failed, ${report.skipped} skipped (${report.total} total, ${report.duration_ms}ms)`,
  );
  lines.push("");
  for (const item of report.results) {
    const tag =
      item.outcome === "pass"
        ? "PASS"
        : item.outcome === "fail"
          ? "FAIL"
          : "SKIP";
    lines.push(`  [${tag}] ${item.id} (${item.duration_ms}ms) - ${item.title}`);
    if (item.detail) {
      lines.push(`         ${item.detail}`);
    }
  }
  return lines.join("\n");
}
