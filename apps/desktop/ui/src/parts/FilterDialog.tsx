import type { StreamSession } from "@app/client";
import { usePlace } from "../router.ts";
import { useProfileName } from "../state.ts";
import { Dialog } from "./Dialog.tsx";
import { FilterFields } from "./FilterFields.tsx";

/** The filters beside the sources they hide. */
export function FilterDialog({ session, close }: { session: StreamSession; close: () => void }) {
  const { hiddenCount, streams } = session;
  const watching = usePlace().route.page === "player";
  return (
    <Dialog title={`Source filters for ${useProfileName()}`} close={close}>
      <FilterFields
        foot={(clear) => (
          <>
            {/* Leaving the player would stop the video. */}
            {watching
              ? <p className="dim">Torrents are set up in Settings.</p>
              : <p><a href="#/settings">Torrent settings</a></p>}
            <div className="actions foot">
              <span role="status">{hiddenText(hiddenCount, streams.length)}</span>
              <button type="button" onClick={clear}>Clear all</button>
              <button type="button" className="primary" onClick={close}>Done</button>
            </div>
          </>
        )}
      />
    </Dialog>
  );
}

function hiddenText(hidden: number, all: number): string {
  if (!all) return "There are no sources here yet.";
  if (!hidden) return `None of the ${all} sources is hidden.`;
  if (hidden === all) return `All ${all} sources are hidden.`;
  return `${hidden} of ${all} sources ${hidden === 1 ? "is" : "are"} hidden.`;
}
