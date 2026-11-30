// The wire codec of the klatch client: protocol constants, errors, and the frame line codec (PROTOCOL.md, version 1).
// Private: import these names from `klatch.ts`, which re-exports the public ones.

export const PROTOCOL_VERSION = 1;

/** The longest line the gateway reads (`MAX_LINE_BYTES` in the Rust codec), newline included. */
export const MAX_LINE_BYTES = 1_048_576;

/** The refusal rules of a line the gateway could not read (PROTOCOL.md, "Refusal rules", and the daemon's first-line
 * limit). Such a refusal carries no `request` and the line is never answered. */
const UNREADABLE_LINE_RULES = new Set(["protocol.decode", "protocol.version", "frame.too_large"]);

/** Whether `frame` is the gateway refusing a line it could not read (and so will never answer). */
export function refusesTheLine(frame: Frame): boolean {
  return frame.type === "refusal" && frame.request == null && UNREADABLE_LINE_RULES.has(String(frame.rule));
}

export class ProtocolError extends Error {}

export class ApiError extends Error {
  code: string;
  detail: string;
  refusals: Frame[];
  constructor(code: string, detail: string, refusals: Frame[] = []) {
    super(`${code}: ${detail}`);
    this.code = code;
    this.detail = detail;
    this.refusals = refusals;
  }
}

export type Frame = { type: string; [key: string]: unknown };

function isPlainObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** The JSON object a line holds, or a ProtocolError. */
function parseFrameObject(line: string): Record<string, unknown> {
  let frame: unknown;
  try {
    frame = JSON.parse(line);
  } catch (e) {
    throw new ProtocolError(`not JSON: ${(e as Error).message}`);
  }
  if (!isPlainObject(frame)) throw new ProtocolError("a frame is a JSON object");
  return frame;
}

/** One line from the gateway as a frame, or null for a blank line. An unknown type or field is not an error. */
export function decodeServerFrame(line: string): Frame | null {
  if (line.trim() === "") return null;
  const f = parseFrameObject(line);
  if (f.v !== PROTOCOL_VERSION) {
    throw new ProtocolError(`protocol version ${JSON.stringify(f.v)} is not supported; this client speaks ${PROTOCOL_VERSION}`);
  }
  if (typeof f.type !== "string") throw new ProtocolError("a frame has a type");
  return f as Frame;
}

export function encodeLine(frame: Record<string, unknown>): string {
  return JSON.stringify({ v: PROTOCOL_VERSION, ...frame }) + "\n";
}

const isReadableRoom = (room: unknown): boolean => typeof room === "string" && !/\p{Surrogate}/u.test(room);
const isAckSeq = (seq: unknown): boolean => Number.isSafeInteger(seq) && (seq as number) >= 0;

/** Throw a TypeError, naming no value, unless an `ack` of `room` up to `seq` is a line the gateway can read: `room` text
 * with no lone surrogate, `seq` a safe non-negative integer, the line within the gateway's limit (#1887). */
export function assertAckReadable(room: string, seq: number): void {
  if (!isReadableRoom(room)) throw new TypeError("an ack's room is text with no lone surrogate");
  if (!isAckSeq(seq)) throw new TypeError("an ack's seq is a non-negative integer");
  if (Buffer.byteLength(encodeLine({ type: "ack", room, seq })) > MAX_LINE_BYTES) throw new TypeError("an ack's room is too long");
}
