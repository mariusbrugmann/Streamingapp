import { useCallback, useEffect, useState } from "react";
import { toAppError, type AddonItem } from "@app/client";
import { Failure, InstallLink, Notice } from "../parts/Notice.tsx";
import { Row } from "../parts/Row.tsx";
import { attempt, useApp, useClient } from "../state.ts";

/** What the results in the app's state are for: this text, asked of these addons. */
let searched: { text: string; addons: AddonItem[] } | null = null;

export function Search({ text }: { text: string }) {
  const client = useClient();
  const groups = useApp((s) => s.rows["search"]);
  const addons = useApp((s) => s.addons);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(() => {
    searched = { text, addons };
    setError(null);
    client.search(text).catch((e: unknown) => setError(toAppError(e).message));
  }, [client, text, addons]);
  useEffect(() => {
    if (text && (text !== searched?.text || addons !== searched.addons)) load();
  }, [text, addons, load]);

  if (!text) {
    return <Notice title="Search">Type a title to search your addons.</Notice>;
  }
  const loading = groups?.filter((g) => g.status === "loading").length ?? 1;
  const failed = groups?.filter((g) => g.status === "error") ?? [];
  const found = groups?.some((g) => g.status === "ready");
  const retry = (rowId: string) => () => void attempt(client.retryRow("search", rowId));

  if (groups?.length === 0) {
    return (
      <Notice title="None of your addons can search" action={<InstallLink />}>
        Install one that supports searching, or look through the lists in Discover.
      </Notice>
    );
  }
  return (
    <>
      <h1>Results for “{text}”</h1>
      <p className="dim" role="status">
        {!groups ? "Searching"
          : loading ? `Still searching ${loading} ${loading === 1 ? "list" : "lists"}`
          : found ? "" : failed.length ? "" : `Nothing found for “${text}”`}
      </p>
      {error && <Failure message={error} retry={load} />}
      {!found && !loading && failed.length > 0 && failed.length === groups?.length && (
        <h2>No addon could be searched</h2>
      )}
      {groups?.filter((g) => g.status !== "loading").map((group) => (
        <Row key={group.rowId} row={group} retry={retry(group.rowId)} />
      ))}
    </>
  );
}
