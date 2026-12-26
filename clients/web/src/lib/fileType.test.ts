import { expect, test } from "vitest";

import { fileKind, fileType } from "./fileType";

test("one file and many files each get plain words", () => {
  expect(fileKind("application/pdf")).toBe("PDF");
  expect(fileKind("text/markdown; charset=utf-8")).toBe("Markdown file");
  expect(fileKind("image/png")).toBe("Image (PNG)");
  expect(fileKind("application/zip")).toBe("Zip archive");
  expect(fileType("application/zip")).toBe("Zip archives");
  expect(fileType("image/png")).toBe("Images (PNG)");
});

test("a type nobody knows is a file, never a raw type name", () => {
  for (const mime of ["", null, undefined, "application/x-thing", "application/octet-stream"])
    expect(fileKind(mime)).toBe("File");
});
