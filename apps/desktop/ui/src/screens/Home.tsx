import { useCallback, useEffect, useState } from "react";
import { toAppError, type CatalogInfo } from "@app/client";
import { ContinueRow } from "../parts/ContinueRow.tsx";
import { Failure, InstallLink, Notice } from "../parts/Notice.tsx";
import { Row } from "../parts/Row.tsx";
import { usePlace } from "../router.ts";
import { attempt, useApp, useClient } from "../state.ts";

/** Which lists the rows on screen came from. */
let loadedFor = "";
const lists = (catalogs: CatalogInfo[]) =>
  catalogs.map((c) => `${c.installId}/${c.kind}/${c.id}`).join("\n");

export function Home() {
  const client = useClient();
  const { returned } = usePlace();
  const addons = useApp((s) => s.addons);
  const catalogs = useApp((s) => s.catalogs);
  const loaded = useApp((s) => s.rows["home"]);
  // The rows of another profile, or of an addon that is gone, stay until new ones come.
  const rows = loaded?.filter((row) => catalogs.some((c) => c.installId === row.installId));
  const [error, setError] = useState<string | null>(null);
  const wanted = lists(catalogs);

  const load = useCallback(() => {
    loadedFor = wanted;
    setError(null);
    client.getHome().catch((e: unknown) => setError(toAppError(e).message));
  }, [client, wanted]);

  useEffect(() => {
    // Going back shows the page as it was.
    if (wanted && !(returned && loadedFor === wanted)) load();
  }, [wanted, returned, load]);

  return (
    <>
      <h1 className="hidden">Home</h1>
      <ContinueRow />
      {!addons.length ? (
        <Notice below title="Nothing is installed yet" action={<InstallLink />}>
          Titles and videos come from addons that you add yourself. Start with one that supplies
          lists and details.
        </Notice>
      ) : !catalogs.length && <NothingToBrowse below />}
      {error && <Failure message={error} retry={load} />}
      {rows?.map((row) => (
        <Row
          key={row.rowId}
          row={row}
          retry={() => void attempt(client.retryRow("home", row.rowId))}
        />
      ))}
    </>
  );
}

export function NothingToBrowse({ below }: { below?: boolean }) {
  return (
    <Notice below={below} title="Nothing to browse yet" action={<InstallLink />}>
      None of the addons in use has a list of titles. Install one that supplies lists, or turn it
      back on.
    </Notice>
  );
}
