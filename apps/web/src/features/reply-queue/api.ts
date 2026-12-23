import { mxr } from "@/api/client";

export interface ReplyQueueMessage {
  id: string;
  thread_id: string;
  account_id?: string;
  subject: string;
  snippet: string;
  date: string;
  from?: { name?: string | null; email: string };
}

export function fetchReplyQueue() {
  return mxr().get("/api/v1/mail/reply-later");
}

export function setReplyLater(messageId: string, flag: boolean) {
  return mxr().post("/api/v1/mail/reply-later/{message_id}", {
    params: { path: { message_id: messageId } },
    body: { flag },
  });
}
