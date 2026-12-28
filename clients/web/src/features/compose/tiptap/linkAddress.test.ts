import { expect, test } from "vitest";

import { linkAddress } from "./linkAddress";

test.each([
  ["https://x.test/a?b=1", "https://x.test/a?b=1"],
  [" x.test/plan ", "https://x.test/plan"],
  ["x.test:8080/plan", "https://x.test:8080/plan"],
  ["x.test:8080?b=1", "https://x.test:8080?b=1"],
  ["x.test:8080#part", "https://x.test:8080#part"],
  ["localhost:3000", "http://localhost:3000"],
  ["localhost:3000/app", "http://localhost:3000/app"],
  ["https://localhost:3000", "https://localhost:3000"],
  ["127.0.0.1:8080", "http://127.0.0.1:8080"],
  ["noor@x.test", "mailto:noor@x.test"],
  ["mailto:noor@x.test", "mailto:noor@x.test"],
  ["tel:+27115550100", "tel:+27115550100"],
])("%s links to %s", (written, href) => {
  expect(linkAddress(written)).toBe(href);
});

test.each(["", "   ", "two words", "plan", "javascript:alert(1)", "data:text/html,x", "https://"])(
  "%j is not an address for a link",
  (written) => {
    expect(linkAddress(written)).toBeNull();
  },
);
