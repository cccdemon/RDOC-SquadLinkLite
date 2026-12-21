// Small shared pieces of the Singularity UI: the invoke signature, error lines
// and fingerprint formatting. Every value shown here is a React text child.

import { errorPayload, errorText } from "../lib/singularity";

/** The `call` of useSingularity: invoke wrapper that rejects with the shell's
 *  error string. */
export type Call = <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>;

/** `busy` is not a failure: the user just tries again. */
export function isBusy(code: string | null): boolean {
  return code === "busy";
}

/** Hex fingerprint in groups of four, for reading aloud / comparing. */
export function groupHex(hex: string): string {
  return (hex.match(/.{1,4}/g) ?? []).join(" ");
}

/** One error (or the neutral `busy` hint) under a form. The payload of
 *  `error:<text>` is shown in mono below the sentence; fingerprints of the
 *  `cert-*` forms are rendered by the views that need them. */
export function ErrorLine({ code }: { code: string | null }) {
  if (!code) return null;
  if (isBusy(code)) {
    return (
      <div className="sg-hint" role="status">
        {errorText(code)}
      </div>
    );
  }
  const payload = code.startsWith("error:") ? errorPayload(code) : null;
  return (
    <div className="err sg-err" role="alert">
      {errorText(code)}
      {payload && <div className="sg-errdetail">{payload}</div>}
    </div>
  );
}

/** Normalise an invoke rejection to the shell's error string. */
export function asCode(e: unknown): string {
  return typeof e === "string" ? e : e instanceof Error ? e.message : String(e);
}
