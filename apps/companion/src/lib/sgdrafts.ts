// What a member has begun in a channel and not sent: the text, its
// mentions, the message it answers, the attached files, and messages whose
// sending failed or is still under way. It is kept per server and channel
// outside the text view, so a look into another channel or a lost
// connection does not throw work away. It lives as long as the window.

import type { MentionPick } from "./mentions";
import type { PendingText, PickedFile, TextMessage } from "./sgtext";

export interface DraftRecord {
  draft: string;
  picks: MentionPick[];
  replyTo: TextMessage | null;
  picked: PickedFile[];
  pending: PendingText[];
}

export function emptyDraft(): DraftRecord {
  return { draft: "", picks: [], replyTo: null, picked: [], pending: [] };
}

export function isEmptyDraft(r: DraftRecord): boolean {
  return r.draft === "" && r.replyTo === null && r.picked.length === 0 && r.pending.length === 0;
}

/** The file handles a record still holds in the shell: attached files and
 *  the not yet uploaded files of failed messages. */
export function heldHandles(r: DraftRecord): string[] {
  return [...r.picked, ...r.pending.filter((p) => p.state === "failed").flatMap((p) => p.files.filter((f) => f.id === null))].map((f) => f.handle);
}

export class DraftStore {
  private byKey = new Map<string, DraftRecord>();

  private static key(serverId: string, channelId: string): string {
    return `${serverId}\n${channelId}`;
  }

  get(serverId: string, channelId: string): DraftRecord {
    return this.byKey.get(DraftStore.key(serverId, channelId)) ?? emptyDraft();
  }

  /** Stores the record; an empty one takes no room. */
  put(serverId: string, channelId: string, r: DraftRecord): void {
    const k = DraftStore.key(serverId, channelId);
    if (isEmptyDraft(r)) this.byKey.delete(k);
    else this.byKey.set(k, r);
  }

  /** Changes the pending messages of a channel whose view is not on
   *  screen: a send that was under way reports here. */
  updatePending(serverId: string, channelId: string, change: (ps: PendingText[]) => PendingText[]): void {
    const r = this.get(serverId, channelId);
    this.put(serverId, channelId, { ...r, pending: change(r.pending) });
  }

  /** Removes everything of one server and returns the file handles that
   *  were still held for it, to be released in the shell. */
  dropServer(serverId: string): string[] {
    const handles: string[] = [];
    for (const [k, r] of [...this.byKey]) {
      if (!k.startsWith(`${serverId}\n`)) continue;
      handles.push(...heldHandles(r));
      this.byKey.delete(k);
    }
    return handles;
  }

  /** Channels of the server that hold something unsent. */
  channelsWithDrafts(serverId: string): string[] {
    return [...this.byKey.keys()].filter((k) => k.startsWith(`${serverId}\n`)).map((k) => k.slice(serverId.length + 1));
  }
}

/** The window's one store. */
export const drafts = new DraftStore();
