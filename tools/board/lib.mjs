// Pure part of the task board: Markdown in, tiles out. See build.mjs.

export const STATES = ["offen", "geplant", "arbeit", "gemacht", "fertig"];
const KEYS = ["id", "titel", "nach", "prüft", "stand", "wer"];
const MARK = { " ": "offen", "~": "arbeit", x: "fertig" };

const list = (v) => (v ?? "").split(",").map((x) => x.trim()).filter(Boolean);
const slug = (t) =>
  t.toLowerCase().replace(/ß/g, "ss").normalize("NFKD").replace(/[\u0300-\u036f]/g, "").replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "").slice(0, 48);

/** Splits a task text into a short title and the rest. */
export function splitTitle(text) {
  const bold = text.match(/^\*\*(.+?)\*\*\s*(.*)$/s);
  if (bold) return [bold[1].replace(/:$/, ""), bold[2].replace(/^[:.]\s*/, "")];
  // The first ":" or "(" outside a code span, unless it comes too early or late.
  let code = false;
  for (let i = 0; i < Math.min(text.length, 110); i++) {
    if (text[i] === "`") code = !code;
    if (code) continue;
    if (text[i] === ":" && text[i + 1] === " " && !/^[A-Z]\d+$/.test(text.slice(0, i)))
      return [text.slice(0, i), text.slice(i + 2)];
    if (text[i] === "(" && i > 12) return [text.slice(0, i).trim(), text.slice(i)];
  }
  return [text, ""];
}

/** The register's rows: id and bold name of every requirement. */
export function parseRegister(md) {
  return [...md.matchAll(/^\| ([AB]\d+) \| (.+?) \|/gm)].map(([, id, cell]) => ({
    id,
    title: cell.match(/\*\*(.+?)\*\*/)?.[1].replace(/[.:]$/, "") ?? cell,
  }));
}

/** Returns { stand, tasks, errors }. */
export function parseBoard(md, registerMd = "") {
  const errors = [];
  const tasks = [];
  const lines = md.replace(/\r\n/g, "\n").split("\n");
  let section = "";
  let area = "";
  for (let i = 0; i < lines.length; i++) {
    const head = lines[i].match(/^(#{2,3}) (?:[\d.]+ )?(.+)$/);
    if (head) {
      area = head[2];
      if (head[1] === "##") section = head[2];
      continue;
    }
    const m = lines[i].match(/^\s*[-*] \[(.)\] (.+)$/);
    if (!m) continue;
    const line = i + 1;
    let raw = m[2];
    while (/^\s+\S/.test(lines[i + 1] ?? "") && !/^\s*[-*] /.test(lines[i + 1])) raw += " " + lines[++i].trim();
    const mark = MARK[m[1].toLowerCase()];
    if (!mark) errors.push(`Zeile ${line}: unbekanntes Kästchen [${m[1]}]`);

    const attr = {};
    const text = raw
      .replace(/<!--(.*?)-->/g, (_, c) => {
        for (const part of c.split("|")) {
          const at = part.indexOf(":");
          const key = part.slice(0, at).trim();
          if (at < 0 || !KEYS.includes(key)) errors.push(`Zeile ${line}: unbekannte Angabe „${part.trim()}“`);
          else attr[key] = part.slice(at + 1).trim();
        }
        return "";
      })
      .trim();
    if (attr.stand && !STATES.includes(attr.stand)) errors.push(`Zeile ${line}: unbekannter Stand „${attr.stand}“`);

    const [title, detail] = attr.titel ? [attr.titel, text] : splitTitle(text);
    tasks.push({
      id: attr.id || slug(title),
      named: Boolean(attr.id),
      title,
      detail,
      area: area || section,
      state: attr.stand || (mark === "fertig" && /am Bildschirm ungesehen/i.test(text) ? "gemacht" : mark ?? "offen"),
      needs: list(attr.nach),
      checks: list(attr["prüft"]),
      who: attr.wer || (/Torsten/.test(area) ? "Torsten" : ""),
    });
  }

  // A requirement that only the register knows still gets a tile.
  const known = new Set(tasks.flatMap((t) => `${t.id} ${t.title} ${t.detail}`.match(/\b[AB]\d+\b/g) ?? []));
  for (const r of parseRegister(registerMd)) {
    if (known.has(r.id)) continue;
    tasks.push({
      id: r.id, named: true, title: `${r.id} ${r.title}`,
      detail: "Steht bisher nur in der Anforderungsliste.",
      area: "Neu aufgenommen", state: "offen", needs: [], checks: [], who: "",
    });
  }

  const byId = new Map();
  for (const t of tasks) {
    if (byId.has(t.id)) errors.push(`Kennung „${t.id}“ ist doppelt vergeben`);
    byId.set(t.id, t);
  }
  for (const t of tasks) {
    for (const d of [...t.needs, ...t.checks])
      if (!byId.has(d)) errors.push(`„${t.id}“ verweist auf „${d}“, das es nicht gibt`);
    // Built, but an open check still names it: not finished.
    if (t.state !== "fertig")
      for (const d of t.checks) {
        const c = byId.get(d);
        if (c && (c.state === "fertig" || c.state === "arbeit")) c.state = "gemacht";
      }
  }
  // A check needs what it checks.
  for (const t of tasks) t.needs = [...new Set([...t.needs, ...t.checks])].filter((d) => byId.has(d));
  for (const t of tasks) {
    t.blockedBy =
      t.state === "fertig" || t.state === "gemacht"
        ? []
        : t.needs.filter((d) => !["fertig", "gemacht"].includes(byId.get(d).state));
  }

  const seen = new Map();
  const visit = (id, path) => {
    if (seen.get(id) === 2) return;
    if (seen.get(id) === 1) {
      errors.push(`Abhängigkeiten im Kreis: ${[...path.slice(path.indexOf(id)), id].join(" → ")}`);
      return;
    }
    seen.set(id, 1);
    for (const d of byId.get(id).needs) visit(d, [...path, id]);
    seen.set(id, 2);
  };
  for (const id of byId.keys()) visit(id, []);

  return { stand: md.match(/^Stand: ([^.\n]+)/m)?.[1] ?? "", tasks, errors };
}
