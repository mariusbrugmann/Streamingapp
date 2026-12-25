import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { toAppError, type AddonTarget, type AppError, type Inspection } from "@app/client";
import { useClient } from "../state.ts";
import { Dialog } from "./Dialog.tsx";
import { kindName, supplies, wantsToKnow, warningText } from "../format.ts";

type Step =
  | { at: "input"; error?: AppError; hint?: string }
  | { at: "checking" }
  | { at: "review"; found: Inspection; error?: AppError; installing?: boolean }
  | { at: "installed"; name: string };

export function InstallDialog({ link = "", listed: from, installed, close, show }: {
  /** Checked at once, like `listed`. Nothing is installed before the user says so. */
  link?: string;
  /** An entry of an addon's list, whose address only the app knows. */
  listed?: { listId: string; index: number };
  installed?: (installId: string) => void;
  close: () => void;
  /** Points at an addon that is already in the list. */
  show: (installId: string) => void;
}) {
  const client = useClient();
  const [text, setText] = useState(link);
  /** Until the user has another link for it. */
  const [listed, setListed] = useState(from);
  const target: AddonTarget = listed ? { type: "listed", ...listed } : { type: "text", text };
  const [step, setStep] = useState<Step>({ at: link || listed ? "checking" : "input" });
  const id = useId();
  const input = useRef<HTMLTextAreaElement>(null);
  /** Goes up with every new check and cancel, so that late answers are recognised. */
  const turn = useRef(0);
  useEffect(() => () => void turn.current++, []);
  useEffect(() => {
    if (step.at === "input") input.current?.focus();
  }, [step.at]);

  const check = async () => {
    if (!listed && !text.trim()) return;
    const mine = ++turn.current;
    setStep({ at: "checking" });
    try {
      const found = await client.inspectAddon(target);
      if (mine === turn.current) setStep({ at: "review", found });
    } catch (error) {
      if (mine === turn.current) setStep({ at: "input", error: toAppError(error) });
    }
  };
  useEffect(() => {
    if (link || listed) void check();
    // Only when it opens.
  }, []);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    void check();
  };
  const install = async (found: Inspection) => {
    setStep({ at: "review", found, installing: true });
    try {
      const { installId, name } = await client.installAddon(target);
      setStep({ at: "installed", name });
      if (listed) installed?.(installId);
    } catch (error) {
      setStep({ at: "review", found, error: toAppError(error) });
    }
  };
  const again = (hint?: string) => {
    turn.current++;
    setListed(undefined);
    if (step.at !== "checking") setText("");
    setStep({ at: "input", hint });
  };
  const configure = async () => {
    try {
      await client.openConfiguration(target);
      again("Its page is open in your browser. Paste the link you get there.");
    } catch (error) {
      setStep({ at: "input", error: toAppError(error) });
    }
  };

  return (
    <Dialog title="Install an addon" close={close}>
      {listed && step.at === "checking" && (
        <div className="actions">
          <span role="status">Checking</span>
          <button type="button" onClick={close}>Cancel</button>
        </div>
      )}
      {listed && step.at === "input" && (
        <>
          {step.error && <p role="alert" className="bad">{step.error.message}</p>}
          <div className="actions">
            <button type="button" className="primary" onClick={() => void check()}>Try again</button>
            <button type="button" onClick={close}>Close</button>
          </div>
        </>
      )}
      {!listed && (step.at === "input" || step.at === "checking") && (
        <form onSubmit={submit}>
          <label htmlFor={id}>The addon’s link, or its manifest as JSON</label>
          <textarea
            id={id}
            ref={input}
            rows={3}
            spellCheck={false}
            autoComplete="off"
            value={text}
            readOnly={step.at === "checking"}
            onChange={(event) => setText(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter" && !event.shiftKey) submit(event);
            }}
          />
          {step.at === "input" && step.error && (
            <p role="alert" className="bad">{step.error.message}</p>
          )}
          {step.at === "input" && step.hint && <p role="status">{step.hint}</p>}
          <div className="actions">
            {step.at === "checking" ? (
              <>
                <span role="status">Checking</span>
                <button type="button" key="cancel" onClick={() => again()}>Cancel</button>
              </>
            ) : (
              <>
                <button type="submit" key="check" className="primary">Check</button>
                <button type="button" onClick={close}>Close</button>
              </>
            )}
          </div>
        </form>
      )}
      {step.at === "review" && (
        <>
          <Offer found={step.found} />
          {step.error && <p role="alert" className="bad">{step.error.message}</p>}
          {step.found.needsConfiguration && (
            <p>This addon has to be set up on its own page. That page then gives you a link.</p>
          )}
          {step.found.installedAs && <p>This addon is already installed.</p>}
          <div className="actions">
            {step.found.installedAs ? (
              <button type="button" className="primary" onClick={() => show(step.found.installedAs!)}>
                Show it
              </button>
            ) : step.found.needsConfiguration ? (
              <button type="button" className="primary" onClick={() => void configure()}>
                Open its page
              </button>
            ) : (
              <button
                type="button"
                className="primary"
                disabled={step.installing}
                onClick={() => void install(step.found)}
              >
                {step.installing ? "Installing" : "Install"}
              </button>
            )}
            {listed
              ? <button type="button" onClick={close}>Cancel</button>
              : <button type="button" onClick={() => again()}>Use another link</button>}
          </div>
        </>
      )}
      {step.at === "installed" && (
        <>
          <p role="status">{step.name} is installed.</p>
          <div className="actions">
            <button type="button" className="primary" onClick={close}>Done</button>
            {!listed && <button type="button" onClick={() => again()}>Install another</button>}
          </div>
        </>
      )}
    </Dialog>
  );
}

function Offer({ found }: { found: Inspection }) {
  return (
    <div className="offer">
      <h3>{found.name}</h3>
      <p className="dim">{found.displayUrl ?? "Pasted, without a link"}</p>
      {found.description && <p className="text">{found.description}</p>}
      <dl>
        <div><dt>Version</dt><dd>{found.version}</dd></div>
        <div><dt>Supplies</dt><dd>{supplies(found.resources).join(", ")}</dd></div>
        {wantsToKnow(found.resources) && (
          <div>
            <dt>Asks for</dt>
            <dd>To be told {wantsToKnow(found.resources)}. That stays off until you allow it.</dd>
          </div>
        )}
        <div><dt>For</dt><dd>{found.types.map(kindName).join(", ")}</dd></div>
      </dl>
      {found.warnings.map((warning) => (
        <p key={warning} className="bad">{warningText(warning)}</p>
      ))}
    </div>
  );
}
