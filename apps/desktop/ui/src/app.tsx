import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { InstallDialog } from "./parts/InstallDialog.tsx";
import { Logo } from "./parts/Logo.tsx";
import { Menu } from "./parts/Menu.tsx";
import { Notice } from "./parts/Notice.tsx";
import { UpdateBar } from "./parts/UpdateBar.tsx";
import { moveWithArrows } from "./parts/arrows.ts";
import { useRestoredPage } from "./restore.ts";
import { go, paths, replace, usePlace, type Route } from "./router.ts";
import { AddonList } from "./screens/AddonList.tsx";
import { Addons } from "./screens/Addons.tsx";
import { Detail } from "./screens/Detail.tsx";
import { Discover } from "./screens/Discover.tsx";
import { Home } from "./screens/Home.tsx";
import { Library } from "./screens/Library.tsx";
import { Notices } from "./screens/Notices.tsx";
import { Player } from "./screens/Player.tsx";
import { Profiles } from "./screens/Profiles.tsx";
import { Search, SHORTEST_SEARCH } from "./screens/Search.tsx";
import { Settings } from "./screens/Settings.tsx";
import { YouTube } from "./screens/YouTube.tsx";
import { attempt, closeTitle, setProblem, useApp, useClient, useProblem } from "./state.ts";
import { keepDark } from "./theme.ts";

/** These fill the window. They keep the title they came from, so that going back finds its sources. */
const WATCHING: Route["page"][] = ["player", "youtube"];

export function App({ extra }: {
  /** Shown in the top bar. */
  extra?: ReactNode;
}) {
  const client = useClient();
  const place = usePlace();
  const { route } = place;
  const ready = useApp((s) => s.ready);
  const startError = useApp((s) => s.startError);
  const profile = useApp((s) => s.profiles.find((p) => p.active)?.id);
  const page = useRef<HTMLElement>(null);
  useRestoredPage(page);
  // Before it is painted, so that the player never flashes.
  useLayoutEffect(() => keepDark(WATCHING.includes(route.page)), [route.page]);

  useEffect(() => setProblem(null), [place.key]);
  useEffect(() => {
    if (route.page !== "title" && !WATCHING.includes(route.page)) closeTitle(client);
  }, [client, route.page]);

  if (startError) {
    return (
      <main ref={page} tabIndex={-1}>
        <Notice title="The app could not start">{startError.message}</Notice>
      </main>
    );
  }
  return (
    <>
      {!WATCHING.includes(route.page) && (
        <header className="top">
          <Logo />
          <nav aria-label="Main">
            <Link to="/" now={route.page === "home"}>Home</Link>
            <Link to="/discover" now={route.page === "discover"}>Discover</Link>
            <Link to="/library" now={route.page === "library"}>Library</Link>
            <Link to="/addons" now={["addons", "addonList", "profiles"].includes(route.page)}>Addons</Link>
            <Link to="/settings" now={route.page === "settings" || route.page === "notices"}>Settings</Link>
          </nav>
          <SearchBox route={route} />
          <ProfileMenu />
          {extra}
        </header>
      )}
      {!WATCHING.includes(route.page) && <UpdateBar />}
      <main ref={page} tabIndex={-1} onKeyDown={moveWithArrows} className={route.page}>
        {ready && (
          // A title belongs to the addons that were asked, so another profile opens it anew.
          <Screen key={`${place.key}/${route.page === "title" ? profile : ""}`} route={route} />
        )}
      </main>
      <Problem />
      {ready && !WATCHING.includes(route.page) && <ReceivedLink />}
    </>
  );
}

function Screen({ route }: { route: Route }) {
  switch (route.page) {
    case "home": return <Home />;
    case "discover": return <Discover {...route} />;
    case "search": return <Search text={route.text} />;
    case "title": return <Detail {...route} />;
    case "library": return <Library />;
    case "addons": return <Addons />;
    case "addonList": return <AddonList {...route} />;
    case "profiles": return <Profiles />;
    case "settings": return <Settings />;
    case "notices": return <Notices />;
    case "player": return <Player />;
    case "youtube": return <YouTube {...route} />;
  }
}

function Link({ to, now, children }: { to: string; now: boolean; children: ReactNode }) {
  return <a href={`#${to}`} aria-current={now ? "page" : undefined}>{children}</a>;
}

function ProfileMenu() {
  const client = useClient();
  const profiles = useApp((s) => s.profiles);
  if (profiles.length < 2) return null;
  return (
    <Menu
      label="Profile"
      value={profiles.find((p) => p.active)?.name ?? ""}
      groups={[{ items: profiles.map((p) => ({ key: p.id, name: p.name, chosen: p.active })) }]}
      choose={(id) => void attempt(client.switchProfile(id))}
      onOpen={nothing}
    />
  );
}

/** The top bar stays anyway. */
const nothing = () => {};

function SearchBox({ route }: { route: Route }) {
  const box = useRef<HTMLInputElement>(null);
  const text = route.page === "search" ? route.text : "";
  const [draft, setDraft] = useState(text);
  const [seen, setSeen] = useState(text);
  if (seen !== text) {
    setSeen(text);
    // Going back changes the text; a search that just started must not undo later typing.
    if (draft.trim() !== text) setDraft(text);
  }

  useEffect(() => {
    const wanted = draft.trim();
    if (wanted === text) return;
    if (route.page === "search") replace(paths.search(wanted));
    else if (wanted.length >= SHORTEST_SEARCH) go(paths.search(wanted));
  }, [draft, text, route.page]);

  return (
    <input
      ref={box}
      type="search"
      aria-label="Search"
      placeholder="Search"
      value={draft}
      onChange={(event) => setDraft(event.target.value)}
    />
  );
}

/** Offers the addon whose link was opened in the browser. */
function ReceivedLink() {
  const client = useClient();
  const link = useApp((s) => s.receivedLink);
  if (!link) return null;
  const dismiss = () => void attempt(client.dismissLink());
  return (
    <InstallDialog
      key={link}
      link={link}
      close={dismiss}
      show={() => {
        dismiss();
        go("/addons");
      }}
    />
  );
}

function Problem() {
  const problem = useProblem();
  return (
    <div role="alert">
      {problem && (
        <div className="problem">
          <span>{problem}</span>
          <button type="button" onClick={() => setProblem(null)}>Close</button>
        </div>
      )}
    </div>
  );
}
