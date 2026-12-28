/* @vitest-environment jsdom */

import { render, screen } from "@testing-library/react";
import { expect, test } from "vitest";

import { AttachmentActions } from "./AttachmentActions";

test("wraps long filenames cleanly and keeps type and size on one line", () => {
  const filename = "quarterly-financial-statement-and-reconciliation-report-final-v12-signed.pdf";
  render(
    <AttachmentActions
      messageId="msg-1"
      attachment={{
        id: "att-1",
        filename,
        mime_type: "application/pdf",
        size_bytes: 2_450_000,
      }}
    />,
  );

  const nameNode = screen.getByTitle(filename);
  expect(nameNode).toHaveClass("wrap-anywhere");
  expect(nameNode).not.toHaveClass("line-clamp-2");

  const metaNode = screen.getByText(/PDF · 2\.3 MB/);
  expect(metaNode).toHaveClass("whitespace-nowrap");
  expect(metaNode).toHaveClass("truncate");
});
