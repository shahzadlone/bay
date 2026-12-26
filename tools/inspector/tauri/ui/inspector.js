"use strict";

const byId = id => document.getElementById(id);
const query = byId("query");
const selection = byId("selection").firstChild;

const contrast = window.matchMedia("(prefers-contrast: more)");
function updateContrast() {
  document.documentElement.dataset.contrast = window.bayContrast || (contrast.matches ? "dark" : "");
}
contrast.addEventListener("change", updateContrast);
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
    const spoken = await window.__TAURI__.core.invoke("announce", { id }).catch(() => false);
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

function inspect({ captured, rows }) {
  byId("captured").dateTime = captured;
  byId("captured").textContent = `Captured ${captured.replace("T", " ").replace(/Z$/, " UTC")}`;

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

  function filter() {
    const value = query.value.trim().toLowerCase();
    visible = entries.filter(({ name, row, button }) => {
      const match = name.includes(value) || row.id.includes(value);
      button.hidden = !match;
      return match;
    });
    byId("count").textContent = value ? `${visible.length} / ${entries.length}` : entries.length;
    notice.hidden = visible.length > 0;
    details.hidden = !notice.hidden;
    if (details.hidden) {
      const message = entries.length ? "No matching workspaces. Press Esc to clear the search." : "No workspaces in this snapshot.";
      if (notice.textContent !== message) notice.textContent = message;
      announce(message);
      main.scrollTop = 0;
    } else {
      select(visible.includes(selected) ? selected : visible[0], false);
    }
  }

  query.disabled = false;
  query.addEventListener("input", filter);
  document.addEventListener("keydown", event => {
    if (event.isComposing || event.altKey) return;
    if (event.ctrlKey || event.metaKey) {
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
      select(visible[visible.indexOf(selected) + delta], event.target !== query);
    } else if (event.key === "PageUp" || event.key === "PageDown") {
      event.preventDefault();
      main.scrollBy(0, (event.key === "PageUp" ? -1 : 1) * main.clientHeight * 0.8);
    } else if (event.key === "Enter" && event.target === query && visible.length) {
      select(selected, true);
    }
  });
  filter();
}

window.__TAURI__.core.invoke("snapshot").then(inspect, () => {
  notice.textContent = "Unable to read the supplied snapshot.";
});
