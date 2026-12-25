import { useCallback, useEffect, useState } from "react";
import { toAppError, type AddonItem, type MetaPreview } from "@app/client";
import { kindName } from "../format.ts";
import { Failure, InstallLink, Notice } from "../parts/Notice.tsx";
import { Row, Strip } from "../parts/Row.tsx";
import { attempt, useApp, useClient } from "../state.ts";

export const SHORTEST_SEARCH = 2;
/** Searching the lists asks nobody, so it need not wait. Addons are asked when typing pauses. */
const ASK_ADDONS_AFTER_MS = 400;

/** What the addons' results in the app's state are for: this text, asked of these addons. */
let searched: { text: string; addons: AddonItem[]; answered: boolean } | null = null;

export function Search({ text }: { text: string }) {
  if (!text) {
    return <Notice title="Search">Type a title to search your lists and addons.</Notice>;
  }
  if (text.length < SHORTEST_SEARCH) {
    return <Notice title="Search">Type one more letter.</Notice>;
  }
  return <Results text={text} />;
}

function Results({ text }: { text: string }) {
  const client = useClient();
  const addons = useApp((s) => s.addons);
  const lists = useApp((s) => s.listSearch);
  const version = useApp((s) => s.listsVersion);
  const rows = useApp((s) => s.rows["search"]);
  /** The text that the addons' results are for. */
  const [answered, setAnswered] = useState(searched?.answered ? searched.text : null);
  const [error, setError] = useState<string | null>(null);
  const [listError, setListError] = useState<string | null>(null);

  const searchLists = useCallback(() => {
    client.searchLists(text).then(
      () => setListError(null),
      (e: unknown) => setListError(toAppError(e).message),
    );
  }, [client, text]);
  // Other addons have other lists.
  useEffect(searchLists, [searchLists, version, addons]);

  const askAddons = useCallback(() => {
    const mine = { text, addons, answered: false };
    searched = mine;
    setError(null);
    client.search(text).then(
      () => {
        // A later search took its place.
        if (searched !== mine) return;
        mine.answered = true;
        setAnswered(text);
      },
      (e: unknown) => {
        if (searched !== mine) return;
        searched = null;
        setError(toAppError(e).message);
      },
    );
  }, [client, text, addons]);
  useEffect(() => {
    // Also after typing something else and taking it back in time.
    if (text === searched?.text && addons === searched.addons) return;
    const wait = setTimeout(askAddons, ASK_ADDONS_AFTER_MS);
    return () => clearTimeout(wait);
  }, [text, addons, askAddons]);

  if (lists?.state === "empty") {
    return (
      <Notice title="Nothing to search yet" action={<InstallLink />}>
        Install an addon that has lists or can search.
      </Notice>
    );
  }
  const groups = answered === text ? rows : undefined;
  // Those for the text before stay until these are there, which takes no time.
  const items = lists?.items ?? [];
  const loading = groups?.filter((g) => g.status === "loading").length ?? 0;
  const failed = groups?.filter((g) => g.status === "error") ?? [];
  const found = items.length > 0 || groups?.some((g) => g.items.length > 0);
  const settled = !!groups && lists?.text === text && !loading;
  const retry = (rowId: string) => () => void attempt(client.retryRow("search", rowId));
  return (
    <>
      <h1>Results for “{text}”</h1>
      <p className="dim" role="status">
        {error ? ""
          : !groups ? "Searching"
          : loading ? `Still searching ${loading} ${loading === 1 ? "list" : "lists"}`
          : settled && !found && !failed.length ? `Nothing found for “${text}”` : ""}
        {lists?.state === "reading" && (
          <span> Your lists are being read for the first time. More titles will appear.</span>
        )}
      </p>
      {listError && <Failure message={listError} retry={searchLists} />}
      {error && <Failure message={error} retry={askAddons} />}
      {settled && !found && failed.length > 0 && failed.length === groups.length && (
        <h2>No addon could be searched</h2>
      )}
      {items.length > 0 && (
        <Strip
          id="lists"
          name="In your lists"
          items={items}
          about={(index) => <About item={items[index]} />}
        />
      )}
      {groups?.filter((g) => g.status !== "loading").map((group) => (
        <Row key={group.rowId} row={group} retry={retry(group.rowId)} />
      ))}
    </>
  );
}

/** Films and series are side by side here. */
function About({ item }: { item: MetaPreview | undefined }) {
  if (!item) return null;
  const parts = [item.releaseInfo, item.kind === "movie" ? null : kindName(item.kind)];
  return <span className="dim">{parts.filter(Boolean).join(", ")}</span>;
}
