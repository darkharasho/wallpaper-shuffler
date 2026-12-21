// Reads the Electron update pill text over CDP (headless harness helper, Task 15).
//   node cdp-pill.mjs <port> wait <text> [timeoutSec]
//   node cdp-pill.mjs <port> watch <shot.py> <outPrefix> <text> [<text>...]
// `watch` runs shot.py (python3 -I shot.py <outPrefix>-<n>.png) the moment the pill first reads
// each text, in order, and logs every text change with its time since start.
import { execFileSync } from "node:child_process";

const [port, mode, ...rest] = process.argv.slice(2);
const targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
const page = targets.find((t) => t.type === "page");
if (!page) throw new Error("no page target");
const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((r, j) => { ws.onopen = r; ws.onerror = j; });
let id = 0;
const pending = new Map();
ws.onmessage = (m) => {
  const d = JSON.parse(m.data);
  if (d.id && pending.has(d.id)) { pending.get(d.id)(d); pending.delete(d.id); }
};
const send = (method, params) => new Promise((r) => {
  const i = ++id; pending.set(i, r); ws.send(JSON.stringify({ id: i, method, params }));
});
const pill = async () => {
  const r = await send("Runtime.evaluate", {
    expression: "document.getElementById('update-pill')?.textContent ?? ''",
    returnByValue: true,
  });
  return r.result?.result?.value ?? "";
};
const t0 = Date.now();
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
if (mode === "wait") {
  const [text, timeout = "40"] = rest;
  while ((Date.now() - t0) / 1000 < Number(timeout)) {
    if ((await pill()) === text) { console.log(`ok ${(Date.now() - t0) / 1000}`); process.exit(0); }
    await sleep(50);
  }
  console.log("timeout"); process.exit(1);
} else if (mode === "watch") {
  const [shot, prefix, ...texts] = rest;
  let last = null, n = 0;
  while (n < texts.length && Date.now() - t0 < 60000) {
    const t = await pill();
    if (t !== last) { console.log(`${(Date.now() - t0) / 1000} ${JSON.stringify(t)}`); last = t; }
    if (t === texts[n]) {
      await sleep(200); // let the pill's 0.15 s CSS transition settle (Rust switches instantly)
      execFileSync("/usr/bin/python3", ["-I", shot, `${prefix}-${n + 1}.png`]);
      console.log(`shot ${n + 1} at ${(Date.now() - t0) / 1000}`);
      n++;
    }
    await sleep(30);
  }
  process.exit(n === texts.length ? 0 : 1);
}
