// Patchouli setup window. Talks to setup/src/main.rs through Tauri commands
// and events. Opened in a plain browser (no window.__TAURI__) it runs against
// a fake backend so the screens can be previewed; add ?state=update|newer|dev
// to the URL to see the other welcome variants.

const tauri = window.__TAURI__ ?? fakeTauri();
const { invoke } = tauri.core;
const { listen } = tauri.event;
const appWindow = tauri.window.getCurrentWindow();

const $ = (id) => document.getElementById(id);
const screens = ["welcome", "running", "progress", "done", "error"];
let info;
let installing = false;

function show(name) {
  for (const s of screens) $(s).hidden = s !== name;
  $("close").hidden = name === "progress";
  $("minimize").hidden = false;
}

// "0.2.0" vs "0.1.0": -1, 0 or 1.
function compareVersions(a, b) {
  const pa = a.split(/[.-]/).map((n) => parseInt(n, 10) || 0);
  const pb = b.split(/[.-]/).map((n) => parseInt(n, 10) || 0);
  for (let i = 0; i < Math.max(pa.length, pb.length); i++) {
    const d = (pa[i] ?? 0) - (pb[i] ?? 0);
    if (d) return Math.sign(d);
  }
  return 0;
}

function note(text, warn = false) {
  $("note").hidden = !text;
  $("note").textContent = text ?? "";
  $("note").classList.toggle("warn", warn);
}

async function init() {
  info = await invoke("info");
  $("product").textContent = info.product;
  $("version").textContent = `Version ${info.version}`;
  $("dir").value = info.existing?.dir || info.defaultDir;
  $("open").textContent = `Open ${info.product}`;
  $("done-title").textContent = `${info.product} is ready`;

  const existing = info.existing;
  if (!info.hasPayload) {
    note("Development build: there's no installer inside, so Install won't do anything.", true);
  } else if (existing) {
    // Keep a missing desktop shortcut missing on updates.
    $("desktop").checked = info.hasDesktopShortcut;
    const cmp = compareVersions(info.version, existing.version || "0");
    if (cmp > 0) {
      $("install").textContent = "Update";
      note(`Updates ${existing.version} to ${info.version}. Your library and settings stay as they are.`);
    } else if (cmp === 0) {
      $("install").textContent = "Reinstall";
      note(`Version ${existing.version} is already installed.`);
    } else {
      $("install").textContent = "Install anyway";
      note(`A newer version (${existing.version}) is already installed. Setup won't replace it with an older one.`, true);
    }
  }
  show("welcome");
  await appWindow.show();
  $("install").focus();
}

async function startInstall() {
  if (installing) return;
  const dir = $("dir").value.trim();
  if (!dir) {
    openOptions(true);
    $("dir").focus();
    return;
  }
  if (await invoke("is_running", { dir })) {
    show("running");
    return;
  }
  installing = true;
  $("progress-title").textContent = $("install").textContent === "Update" ? "Updating" : "Installing";
  setProgress(0, "Getting ready…");
  show("progress");
  try {
    await invoke("install", { dir, desktop: $("desktop").checked });
  } catch (err) {
    installing = false;
    fail(String(err));
  }
}

function setProgress(percent, file) {
  const p = Math.max(0, Math.min(100, Math.round(percent)));
  $("fill").style.width = `${p}%`;
  $("bar").setAttribute("aria-valuenow", String(p));
  $("percent").textContent = `${p}%`;
  if (file !== undefined) $("file").textContent = file || "Finishing up…";
}

function fail(message) {
  $("error-message").textContent = message;
  show("error");
}

function openOptions(open) {
  $("options").hidden = !open;
  $("card").classList.toggle("compact", open);
  $("toggle-options").setAttribute("aria-expanded", String(open));
  $("toggle-options").textContent = open ? "Hide options" : "Options";
}

listen("progress", (e) => setProgress(e.payload.percent, e.payload.file));
listen("finished", (e) => {
  installing = false;
  if (e.payload.ok) {
    setProgress(100, "");
    show("done");
    $("open").focus();
  } else {
    fail(e.payload.error || "Something went wrong.");
  }
});

$("install").addEventListener("click", startInstall);
$("retry").addEventListener("click", () => show("welcome"));
$("retry-running").addEventListener("click", startInstall);
$("back-running").addEventListener("click", () => show("welcome"));
$("toggle-options").addEventListener("click", () => openOptions($("options").hidden));
$("browse").addEventListener("click", async () => {
  const dir = await invoke("pick_folder", { current: $("dir").value });
  if (dir) $("dir").value = dir;
});
$("open").addEventListener("click", async () => {
  try {
    await invoke("launch", { dir: $("dir").value.trim() });
    await appWindow.close();
  } catch (err) {
    fail(String(err));
  }
});
for (const id of ["close", "finish", "error-close"]) {
  $(id).addEventListener("click", () => appWindow.close());
}
$("minimize").addEventListener("click", () => appWindow.minimize());
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape" && !installing) appWindow.close();
});
// No browser context menu or reload shortcuts in an installer.
document.addEventListener("contextmenu", (e) => {
  if (!e.target.closest("input")) e.preventDefault();
});

// Falling pixel leaves. Sizes are whole multiples of the 32 px sprite.
(function plantLeaves() {
  const box = $("leaves");
  const count = 11;
  for (let i = 0; i < count; i++) {
    const img = document.createElement("img");
    img.src = "leaf.png";
    img.alt = "";
    const size = i % 4 === 0 ? 32 : 16;
    img.width = img.height = size;
    img.style.left = `${(i / count) * 100 + (i % 2 ? 3 : -2)}%`;
    img.style.opacity = size === 32 ? "0.55" : "0.35";
    img.style.animationDuration = `${11 + ((i * 7) % 9)}s`;
    img.style.animationDelay = `${-i * 1.9}s`;
    img.style.setProperty("--sway", `${i % 2 ? 24 : -24}px`);
    img.style.setProperty("--rest", `${(i * 37) % 90}%`);
    box.appendChild(img);
  }
})();

init().catch((err) => fail(String(err)));

// ---------------------------------------------------------------------------
// Browser preview only.
function fakeTauri() {
  const state = new URLSearchParams(location.search).get("state");
  const handlers = {};
  const emit = (name, payload) => (handlers[name] || []).forEach((h) => h({ payload }));
  const existing =
    state === "update"
      ? { dir: "C:\\Users\\you\\AppData\\Local\\Patchouli", version: "0.0.9" }
      : state === "newer"
        ? { dir: "C:\\Users\\you\\AppData\\Local\\Patchouli", version: "0.3.0" }
        : null;
  const commands = {
    info: () => ({
      product: "Patchouli",
      version: "0.1.0",
      defaultDir: "C:\\Users\\you\\AppData\\Local\\Patchouli",
      existing,
      hasDesktopShortcut: true,
      hasPayload: state !== "dev",
    }),
    is_running: () => state === "running",
    pick_folder: () => "D:\\Apps\\Patchouli",
    launch: () => null,
    install: () => {
      const files = ["patchouli.exe", "resources\\players.toml", "resources\\anime-relations.txt", "uninstall.exe"];
      let p = 0;
      const t = setInterval(() => {
        p += 3 + Math.random() * 6;
        if (p >= 100) {
          clearInterval(t);
          if (state === "fail") emit("finished", { ok: false, error: "The installer stopped with code 2." });
          else emit("finished", { ok: true, error: null });
          return;
        }
        emit("progress", { percent: p, file: files[Math.min(files.length - 1, Math.floor(p / 26))] });
      }, 160);
      return null;
    },
  };
  return {
    core: { invoke: async (cmd, args) => commands[cmd](args) },
    event: { listen: async (name, h) => ((handlers[name] ||= []).push(h), () => {}) },
    window: { getCurrentWindow: () => ({ show: async () => {}, close: async () => {}, minimize: async () => {} }) },
  };
}
