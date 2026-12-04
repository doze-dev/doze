// The console's fetch client. Every request carries `X-Console: 1`, the proof the server's API guard asks for (a page on
// another site cannot send a custom header without a CORS preflight, which the console never grants). A refusal comes back
// as `{ code, message }` and is thrown as an ApiFailure with those words.
import { untilStaying } from "../lib/leaving";
import { isClosed, markClosed } from "./closed";
import type { ApiError } from "./types/ApiError";

/** The console's root (`--console-prefix`), named by the server in index.html; empty at `/`. */
export const basePath: string = (() => {
  const meta = typeof document === "undefined" ? null : document.querySelector('meta[name="doze-base"]');
  const v = meta?.getAttribute("content") ?? "";
  return v === "/" ? "" : v.replace(/\/$/, "");
})();

export class ApiFailure extends Error {
  readonly code: string;
  readonly status: number;
  /** The state a write's refusal carries beside its words (`{ code, message, detail }`), if any. */
  readonly detail: unknown;
  constructor(status: number, body: ApiError & { detail?: unknown }) {
    super(body.message);
    this.name = "ApiFailure";
    this.code = body.code;
    this.status = status;
    this.detail = body.detail;
  }
}

function isApiError(v: unknown): v is ApiError {
  return typeof v === "object" && v !== null && typeof (v as ApiError).code === "string" && typeof (v as ApiError).message === "string";
}

export async function api<T>(path: string, init: RequestInit = {}, signal?: AbortSignal): Promise<T> {
  const headers = new Headers(init.headers);
  headers.set("X-Console", "1");
  headers.set("Accept", "application/json");
  let res: Response;
  let text: string;
  try {
    // A page being left sends nothing (lib/leaving.ts).
    await untilStaying(signal);
    res = await fetch(`${basePath}${path}`, { ...init, headers, credentials: "same-origin", signal });
    // The body can be cut too (the broker killed mid-answer): the same words, not the browser's "Load failed".
    text = await res.text();
  } catch (e) {
    if ((e as Error).name === "AbortError") throw e;
    throw new ApiFailure(0, { code: "UNREACHABLE", message: "The console did not answer. Is doze-kafka still running?" });
  }
  let body: unknown;
  try {
    body = text ? JSON.parse(text) : null;
  } catch {
    body = null;
  }
  if (!res.ok) {
    if (isClosed(body)) markClosed(body.message);
    throw new ApiFailure(res.status, isApiError(body) ? body : { code: `HTTP_${res.status}`, message: `The console answered ${res.status}.` });
  }
  return body as T;
}
