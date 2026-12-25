import { useCallback, useEffect } from "react";
import { currentPlace, goBackTo } from "../router.ts";
import { attempt, useApp, useClient } from "../state.ts";

const PLAYER = "https://www.youtube-nocookie.com/embed/";

/** YouTube's own player. It says nothing to the app, so no position is saved. */
export function YouTube({ id, name }: { id: string; name: string }) {
  const client = useClient();
  const fullscreen = useApp((s) => s.fullscreen);
  const leave = useCallback(() => {
    const { from } = currentPlace();
    goBackTo(from ?? "/", from);
  }, []);

  useEffect(() => {
    // Two videos at once would be heard together.
    void attempt(client.stop());
    return () => {
      if (client.state().fullscreen) void attempt(client.setFullscreen(false));
    };
  }, [client]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      if (fullscreen) void attempt(client.setFullscreen(false));
      else leave();
    };
    addEventListener("keydown", onKey);
    return () => removeEventListener("keydown", onKey);
  }, [client, fullscreen, leave]);

  return (
    <div className="youtube">
      <header className="bar">
        <button type="button" onClick={leave}>Back</button>
        <h1>{name || "YouTube"}</h1>
        <div className="actions">
          {/* The player inside the page can only fill the page. */}
          <button type="button" onClick={() => void attempt(client.setFullscreen(!fullscreen))}>
            {fullscreen ? "Leave fullscreen" : "Fullscreen"}
          </button>
          <button
            type="button"
            onClick={() => void attempt(client.openLink({ type: "youtube", id }))}
          >
            Open in browser
          </button>
        </div>
      </header>
      <iframe
        title={name || "YouTube"}
        src={`${PLAYER}${id}?autoplay=1&fs=0&rel=0`}
        allow="autoplay; encrypted-media"
        sandbox="allow-scripts allow-same-origin allow-popups allow-presentation"
        // Without it YouTube refuses to play.
        referrerPolicy="strict-origin-when-cross-origin"
      />
    </div>
  );
}
