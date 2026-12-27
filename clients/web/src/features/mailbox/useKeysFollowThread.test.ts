/* @vitest-environment jsdom */

import { act, renderHook } from "@testing-library/react";
import { beforeEach, describe, expect, test } from "vitest";

import { useMailboxPane } from "@/state/mailboxPaneStore";

import { useKeysFollowThread } from "./useKeysFollowThread";

const activePane = () => useMailboxPane.getState().activePane;

function mount(opened?: string) {
  return renderHook((props: { threadId?: string }) => useKeysFollowThread(props.threadId), {
    initialProps: { threadId: opened },
  });
}

beforeEach(() => useMailboxPane.setState({ activePane: "mailbox" }));

describe("who gets the keys when an email opens", () => {
  test("the email, when a reload or an address opened it", () => {
    mount("old");
    expect(activePane()).toBe("reader");
  });

  test("the email, when a link replaces the one that the list opened", () => {
    const { result, rerender } = mount();
    act(() => result.current("first", { focusReader: false }));
    rerender({ threadId: "first" });
    expect(activePane()).toBe("mailbox");
    rerender({ threadId: "linked" });
    expect(activePane()).toBe("reader");
  });

  test("the list again, after the email closes", () => {
    const { rerender } = mount("old");
    rerender({ threadId: undefined });
    expect(activePane()).toBe("mailbox");
  });

  test("the email, when a link opens one that the list opened before", () => {
    const { result, rerender } = mount();
    act(() => result.current("first", { focusReader: false }));
    rerender({ threadId: "first" });
    rerender({ threadId: undefined });
    rerender({ threadId: "first" });
    expect(activePane()).toBe("reader");
  });
});
