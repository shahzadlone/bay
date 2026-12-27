"use strict";

const byId = id => document.getElementById(id);
const query = byId("query");
const selection = byId("selection").firstChild;

const contrast = window.matchMedia("(prefers-contrast: more)");
function updateContrast() {
  document.documentElement.dataset.contrast = window.bayContrast || (contrast.matches ? "dark" : "");
}
contrast.addEventListener("change", updateContrast);
window.addEventListener("bay-contrast", updateContrast);
updateContrast();

let lastMessage = "";
let lastId = null;
let announcement;
function announce(message, id = null) {
  if (message === lastMessage && id === lastId) return;
  lastMessage = message;
  lastId = id;
  clearTimeout(announcement);
  selection.data = "\u00a0";
  if (!message) return;
  announcement = setTimeout(async () => {
    if (document.activeElement !== query) return;
    const spoken = await window.__TAURI__.core.invoke("announce", { id, captured: byId("captured").dateTime, missing }).catch(() => false);
    if (!spoken && message === lastMessage && id === lastId) selection.data = message;
  }, 250);
}
const library = byId("library");
const notice = byId("notice");
const details = document.querySelector("article");
const main = document.querySelector("main");

function text(tag, value) {
  const node = document.createElement(tag);
  node.textContent = value;
  return node;
}

function describe(row) {
  for (const field of ["name", "id", "phase", "mode", "barrier", "settings", "git", "memory", "processes", "history"]) {
    byId(field).textContent = row[field];
  }
  const attention = byId("attention");
  attention.textContent = row.attention ? "Needs attention" : "No flags";
  attention.classList.toggle("warning", row.attention);
  byId("share").hidden = row.memory_percent === null;
  if (row.memory_percent !== null) {
    byId("usage").value = row.memory_percent;
    byId("percent").textContent = `${row.memory_percent}% of host`;
  }
  byId("recent").replaceChildren(...row.recent.map(line => text("li", line)));
}

// Keep the guide inert. Never insert a name, flag or command supplied by a workspace.
const commands = byId("commands");
const guide = byId("guide");
const find = byId("find-command");
const examples = byId("examples");
function showGuide(row) {
  byId("target").textContent = `${row.name} · ${row.id}`;
  const help = [
    ["Git and run status", `bay status ${row.id} --compact --git`, "Inspect local changes and known upstream state without fetching."],
    ["Next open", `bay plan ${row.id}`, "Check the barrier and network. Output may expose host paths and entry arguments."],
    ["Memory and processes", `bay resources ${row.id}`, "Check scope readings without starting work. No guest metrics for VM barriers."],
    ["Checkpoint history", `bay checkpoint list --id ${row.id}`, "List retained points. Requires a stopped workspace and may complete pending recovery."],
    ["Configuration", `bay config explain --id ${row.id}`, "Requires a stopped workspace and may complete pending recovery. Output may expose paths and arguments."],
  ];
  function filterExamples() {
    const words = find.value.trim().toLowerCase().split(/\s+/);
    const matches = help.filter(parts => {
      const label = parts.join(" ").toLowerCase();
      return words.every(word => label.includes(word));
    });
    byId("matches").textContent = matches.length ? `${matches.length} of ${help.length} commands` : "No matching commands";
    examples.replaceChildren(...matches.map(([title, command, description]) => {
      const section = document.createElement("section");
      section.append(text("h3", title), text("code", command), text("p", description));
      return section;
    }));
    examples.scrollTop = 0;
    guide.scrollTop = 0;
  }
  find.value = "";
  find.oninput = filterExamples;
  filterExamples();
  guide.showModal();
  find.focus();
}
guide.addEventListener("keydown", event => {
  if (event.isComposing || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
  if (event.key !== "PageDown" && event.key !== "PageUp") return;
  event.preventDefault();
  // Short windows scroll the whole dialog instead of a nested results region.
  const pane = getComputedStyle(examples).overflowY === "visible" ? guide : examples;
  const delta = event.key === "PageDown" ? 1 : -1;
  pane.scrollBy(0, delta * pane.clientHeight * 0.8);
});
byId("dismiss").addEventListener("click", () => guide.close());

let picked = null;
let missing = false;
function inspect({ captured, rows }) {
  byId("captured").dateTime = captured;
  byId("captured").textContent = `Captured ${captured.replace("T", " ").replace(/Z$/, " UTC")}`;

  const restoreFocus = library.contains(document.activeElement);
  const scroll = main.scrollTop;
  const prior = picked;
  if (guide.open && !rows.some(row => row.id === prior &&
      byId("target").textContent === `${row.name} · ${row.id}`)) guide.close();
  if (prior && !rows.some(row => row.id === prior)) {
    missing = true;
    picked = null;
  }
  const counts = new Map();
  for (const { name } of rows) counts.set(name, (counts.get(name) || 0) + 1);
  const entries = rows.map(row => {
    const button = document.createElement("button");
    button.setAttribute("role", "option");
    button.setAttribute("aria-selected", "false");
    button.tabIndex = -1;
    button.append(text("strong", row.name), text("small", `${row.mode} · ${row.phase}`));
    if (row.attention) {
      const flag = text("span", "!");
      flag.className = "warning";
      flag.title = "Needs attention";
      flag.setAttribute("aria-label", flag.title);
      button.append(flag);
    }
    const identity = counts.get(row.name) > 1 ? `, UUID ${row.id}` : "";
    const label = `${row.name}, ${row.mode}, ${row.phase}${row.attention ? ", needs attention" : ""}${identity}`;
    if (identity) button.append(text("small", row.id));
    button.setAttribute("aria-label", label);
    const entry = { row, button, label, name: row.name.toLowerCase() };
    button.addEventListener("click", () => select(entry, true));
    return entry;
  });
  library.replaceChildren(...entries.map(entry => entry.button));
  let visible = entries;
  let selected;

  function select(entry, focus) {
    if (!entry) return;
    if (entry !== selected) {
      if (selected) {
        selected.button.setAttribute("aria-selected", "false");
        selected.button.setAttribute("aria-label", selected.label);
        selected.button.tabIndex = -1;
      }
      selected = entry;
      picked = entry.row.id;
      missing = false;
      details.hidden = false;
      commands.disabled = false;
      notice.hidden = true;
      entry.button.setAttribute("aria-selected", "true");
      entry.button.setAttribute("aria-label", `Selected: ${entry.label}`);
      entry.button.tabIndex = 0;
      describe(entry.row);
      main.scrollTop = 0;
    }
    // Filtering, including recovery from zero matches, keeps focus in search.
    const message = !focus && document.activeElement === query ? `Selected: ${entry.label}` : "";
    announce(message, entry.row.id);
    if (focus) entry.button.focus({ preventScroll: true });
    entry.button.scrollIntoView({ block: "nearest" });
  }

  function filter(refresh = false) {
    if (!refresh) missing = false;
    const value = query.value.trim().toLowerCase();
    visible = entries.filter(({ name, row, button }) => {
      const match = name.includes(value) || row.id.includes(value);
      button.hidden = !match;
      return match;
    });
    byId("count").textContent = value ? `${visible.length} / ${entries.length}` : entries.length;
    if (refresh && picked && visible.length && !visible.some(entry => entry.row.id === picked)) {
      missing = true;
      picked = null;
    }
    notice.hidden = !missing && visible.length > 0;
    details.hidden = !notice.hidden;
    commands.disabled = details.hidden;
    if (details.hidden) {
      const message = missing ? "Selection no longer available. Choose a workspace." :
        entries.length ? "No matching workspaces. Press Esc to clear the search." : "No workspaces in this snapshot.";
      if (notice.textContent !== message) notice.textContent = message;
      announce(message);
      main.scrollTop = 0;
    } else {
      select(visible.find(entry => entry.row.id === picked) || visible[0], refresh && restoreFocus);
    }
  }

  commands.onclick = () => showGuide(selected.row);
  query.disabled = false;
  query.oninput = () => filter();
  document.onkeydown = event => {
    if (event.isComposing || event.altKey || guide.open) return;
    if (event.ctrlKey || event.metaKey) {
      if (event.key.toLowerCase() === "k" && !commands.disabled) {
        event.preventDefault();
        showGuide(selected.row);
        return;
      }
      if (event.key.toLowerCase() === "f") {
        event.preventDefault();
        query.focus();
        query.select();
      }
      return;
    }
    if (event.key === "Escape") {
      event.preventDefault();
      query.value = "";
      filter();
      query.blur();
      selected?.button.focus();
    } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const delta = event.key === "ArrowDown" ? 1 : -1;
      const index = selected ? visible.indexOf(selected) + delta : delta > 0 ? 0 : visible.length - 1;
      select(visible[index], event.target !== query);
    } else if (event.key === "PageUp" || event.key === "PageDown") {
      event.preventDefault();
      main.scrollBy(0, (event.key === "PageUp" ? -1 : 1) * main.clientHeight * 0.8);
    } else if (event.key === "Enter" && event.target === query && visible.length) {
      select(selected || visible[0], true);
    }
  };
  filter(true);
  if (prior && prior === picked && !details.hidden) main.scrollTop = scroll;
  if (restoreFocus && details.hidden) query.focus();
  if (guide.open && details.hidden) guide.close();
}

async function refresh() {
  const status = byId("feed");
  try {
    const previous = byId("captured").dateTime || null;
    const [label, active, frame] = await window.__TAURI__.core.invoke("snapshot", { previous });
    if (status.textContent !== label) status.textContent = label;
    status.classList.toggle("warning", label.includes("last snapshot"));
    if (frame) inspect(frame);
    if (active) setTimeout(refresh, 1000);
  } catch {
    status.textContent = "Refresh unavailable";
    status.classList.add("warning");
    if (!picked) notice.textContent = "Unable to read the supplied snapshot.";
  }
}
refresh();
