import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AnimeDialog } from "./components/AnimeDialog";
import { CommandPalette } from "./components/CommandPalette";
import { ContextMenu, type MenuState } from "./components/ContextMenu";
import { Icon, type IconName } from "./components/Icon";
import { Mascot } from "./components/Mascot";
import { AppContext, type AppActions, type Page } from "./lib/context";
import { usePref } from "./lib/prefs";
import {
  keys,
  queryClient,
  useBackendEvents,
  useCurrentAccount,
  useList,
  useQueue,
  useSettings,
  useTorrents,
  useTracking,
  useUpdateSettings,
} from "./lib/queries";
import { api, errorMessage } from "./api";
import { useColorScheme } from "./lib/theme";
import { HistoryPage } from "./pages/HistoryPage";
import { HomePage } from "./pages/HomePage";
import { LibraryPage } from "./pages/LibraryPage";
import { ListPage } from "./pages/ListPage";
import { ComparePage } from "./pages/ComparePage";
import { ProfilePage } from "./pages/ProfilePage";
import { SchedulePage } from "./pages/SchedulePage";
import { SearchPage } from "./pages/SearchPage";
import { SeasonsPage } from "./pages/SeasonsPage";
import { SequelsPage } from "./pages/SequelsPage";
import { SettingsPage } from "./pages/SettingsPage";
import { TorrentsPage } from "./pages/TorrentsPage";

type NavItem = { id: Page; label: string; icon: IconName };

const NAV: { label: string; items: NavItem[] }[] = [
  {
    label: "Tracking",
    items: [
      { id: "home", label: "Home", icon: "home" },
      { id: "list", label: "Anime List", icon: "list" },
      { id: "schedule", label: "Schedule", icon: "clock" },
      { id: "history", label: "History", icon: "history" },
    ],
  },
  {
    label: "Discover & local",
    items: [
      { id: "search", label: "Search", icon: "search" },
      { id: "seasons", label: "Seasons", icon: "calendar" },
      { id: "sequels", label: "Sequels", icon: "layers" },
      { id: "compare", label: "Compare lists", icon: "compare" },
      { id: "library", label: "Library", icon: "folder" },
      { id: "torrents", label: "Torrents", icon: "download" },
    ],
  },
];

export default function App() {
  const [page, setPage] = usePref<Page>("page", "home");
  const [dialog, setDialog] = useState<{ id: number; tab: "details" | "entry" | "settings" } | null>(null);
  const [menu, setMenu] = useState<MenuState | null>(null);
  const [toast, setToast] = useState<string | null>(null);
  const toastTimer = useRef<number | undefined>(undefined);

  const { data: settings } = useSettings();
  const updateSettings = useUpdateSettings();
  useColorScheme(settings?.["app.colorScheme"]);
  const sync = useBackendEvents();
  const { data: list } = useList();
  const { connected, account } = useCurrentAccount();
  const syncNow = useCallback(() => void sync.syncNow(), [sync]);
  const { data: torrents } = useTorrents();
  const counts: Partial<Record<Page, number>> = {
    list: list?.length,
    torrents: torrents?.items.filter((i) => i.state === "selected").length,
  };

  const toggleTheme = () => {
    const current = settings?.["app.colorScheme"] ?? "system";
    const prefersDark = window.matchMedia("(prefers-color-scheme: dark)").matches;
    const isDark = current === "dark" || (current === "system" && prefersDark);
    updateSettings.mutate((s) => ({ ...s, "app.colorScheme": isDark ? "light" : "dark" }));
  };

  const notify = useCallback((message: string) => {
    setToast(message);
    window.clearTimeout(toastTimer.current);
    toastTimer.current = window.setTimeout(() => setToast(null), 3500);
  }, []);

  const actions = useMemo<AppActions>(
    () => ({
      navigate: setPage,
      openAnime: (id, tab = "details") => setDialog({ id, tab }),
      showMenu: setMenu,
      notify,
    }),
    [setPage, notify],
  );

  // Block the browser's own context menu outside inputs.
  useEffect(() => {
    const block = (e: MouseEvent) => {
      const target = e.target as HTMLElement;
      if (!target.closest("input, textarea, [contenteditable]")) e.preventDefault();
    };
    window.addEventListener("contextmenu", block);
    return () => window.removeEventListener("contextmenu", block);
  }, []);

  return (
    <AppContext.Provider value={actions}>
      <div className="shell">
        <nav className="sidebar" aria-label="Main">
          <div className="brand-row">
            <div className="brand">
              <span className="brand-mark" aria-hidden="true">
                <Mascot size={32} />
              </span>
              Patchouli
            </div>
            <button
              className="theme-toggle"
              title="Toggle light / dark theme"
              aria-label="Toggle light or dark theme"
              onClick={toggleTheme}
            >
              <Icon name="contrast" size={16} />
            </button>
          </div>
          {NAV.map((group) => (
            <div key={group.label} className="nav-group" role="group" aria-label={group.label}>
              <span className="nav-group-label" aria-hidden="true">
                {group.label}
              </span>
              {group.items.map((item) => (
                <NavButton
                  key={item.id}
                  item={item}
                  count={counts[item.id]}
                  active={page === item.id}
                  onClick={() => setPage(item.id)}
                />
              ))}
            </div>
          ))}
          <div className="sidebar-spacer" />
          <div className="sidebar-footer">
            <button
              className={page === "profile" ? "account-chip active" : "account-chip"}
              aria-current={page === "profile" ? "page" : undefined}
              onClick={() => setPage(account?.username ? "profile" : "settings")}
              title={account?.username ? "Profile" : "Log in under Settings"}
            >
              <span className="account-avatar" aria-hidden="true">
                {(account?.username ?? "?").charAt(0).toUpperCase()}
              </span>
              <span className="account-meta">
                <span className="title-ellipsis" style={{ fontWeight: 600, fontSize: 13 }}>
                  {account?.username || "Not logged in"}
                </span>
                <span className="small muted title-ellipsis">
                  {connected ? `${connected.name} · ${list?.length ?? 0} titles` : "Sign in"}
                </span>
              </span>
            </button>
            <button
              className={page === "settings" ? "footer-settings active" : "footer-settings"}
              aria-current={page === "settings" ? "page" : undefined}
              aria-label="Settings"
              title="Settings"
              onClick={() => setPage("settings")}
            >
              <Icon name="settings" size={16} />
            </button>
          </div>
        </nav>

        <main className="content">
          {page === "home" && <HomePage sync={sync} />}
          {page === "list" && <ListPage />}
          {page === "schedule" && <SchedulePage />}
          {page === "search" && <SearchPage />}
          {page === "history" && <HistoryPage />}
          {page === "library" && <LibraryPage />}
          {page === "seasons" && <SeasonsPage />}
          {page === "sequels" && <SequelsPage />}
          {page === "torrents" && <TorrentsPage />}
          {page === "profile" && <ProfilePage />}
          {page === "compare" && <ComparePage />}
          {page === "settings" && <SettingsPage />}
        </main>

        <StatusBar
          sync={sync}
          page={page}
          onNotify={notify}
          onOpenAccounts={() => setPage("settings")}
        />
      </div>

      {dialog && (
        <AnimeDialog
          key={dialog.id}
          animeId={dialog.id}
          initialTab={dialog.tab}
          onClose={() => setDialog(null)}
        />
      )}
      {menu && <ContextMenu menu={menu} onClose={() => setMenu(null)} />}
      <CommandPalette onSyncNow={syncNow} />
      {toast && (
        <div className="toast" role="status">
          {toast}
        </div>
      )}
    </AppContext.Provider>
  );
}

function DetectionStatus({ page, onNotify }: { page: Page; onNotify: (msg: string) => void }) {
  const { data: settings } = useSettings();
  const { data: tracking } = useTracking();
  if (!(settings?.["track.detection.enabled"] ?? true)) {
    return <span className="muted">Detection: off</span>;
  }
  const playing = tracking?.nowPlaying;
  const update = tracking?.update;
  if (!playing) return <span className="muted">Detection: on</span>;
  const episode = playing.episodes.length ? ` #${playing.episodes.join("–")}` : "";
  const suffix =
    update?.phase === "countdown"
      ? update.byPosition
        ? ` · ${update.positionPercent}% of ${update.watchedAtPercent}%`
        : ` · updating in ${update.remainingSecs}s`
      : update?.phase === "committed"
        ? " · updated"
        : update?.phase === "confirming"
          ? " · waiting for you"
          : "";
  const canAcceptNow =
    page !== "home" && (update?.phase === "waitingForClose" || update?.phase === "confirming");

  async function acceptNow() {
    try {
      const next = await api.acceptUpdate();
      queryClient.setQueryData(keys.tracking, (old: typeof tracking) => (old ? { ...old, update: next } : old));
      onNotify("Updated list.");
    } catch (e) {
      onNotify(errorMessage(e));
    }
  }

  return (
    <span className="inline" style={{ minWidth: 0, gap: 6 }}>
      <Icon name="play" size={12} />
      <span className="status-playing" title={playing.file ?? playing.title}>
        {playing.title || playing.player}
        {episode}
        {suffix}
      </span>
      {canAcceptNow && (
        <button className="status-mini-btn" onClick={() => void acceptNow()}>
          Update now
        </button>
      )}
    </span>
  );
}

function NavButton({
  item,
  active,
  count,
  onClick,
}: {
  item: NavItem;
  active: boolean;
  count?: number;
  onClick: () => void;
}) {
  return (
    <button className={active ? "nav-item active" : "nav-item"} aria-current={active ? "page" : undefined} onClick={onClick}>
      <Icon name={item.icon} />
      <span>{item.label}</span>
      {!!count && <span className="nav-count">{count}</span>}
    </button>
  );
}

function StatusBar({
  sync,
  page,
  onNotify,
  onOpenAccounts,
}: {
  sync: ReturnType<typeof useBackendEvents>;
  page: Page;
  onNotify: (msg: string) => void;
  onOpenAccounts: () => void;
}) {
  const { connected, account } = useCurrentAccount();
  const { data: queue } = useQueue();
  const pending = queue?.length ?? 0;
  const dotClass = sync.error
    ? "status-dot danger"
    : pending > 0
      ? "status-dot warn"
      : connected
        ? "status-dot"
        : "status-dot muted";

  return (
    <footer className="statusbar">
      <span className={sync.busy ? "status-sync busy" : "status-sync"}>
        <span className={dotClass} aria-hidden="true" />
        <Icon name="sync" size={14} />
        {sync.busy
          ? "Syncing…"
          : connected
            ? `${connected.name}: ${connected.username}`
            : account?.username
              ? `${account.name}: not connected`
              : "Not logged in"}
      </span>
      {pending > 0 && (
        <span>
          {pending} unsent change{pending === 1 ? "" : "s"}
        </span>
      )}
      {sync.error && (
        <span className="status-error" title={sync.error}>
          {sync.error}
          {sync.unauthorized && (
            <button className="link" onClick={onOpenAccounts}>
              Log in again
            </button>
          )}
          <button className="link" onClick={sync.clearError}>
            Dismiss
          </button>
        </span>
      )}
      <span className="statusbar-spacer" />
      <DetectionStatus page={page} onNotify={onNotify} />
    </footer>
  );
}
