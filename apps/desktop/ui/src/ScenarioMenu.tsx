import type { Scenario, ScenarioName } from "@app/client/mock";

type Scenarios = Record<ScenarioName, Scenario>;

export function currentScenario(scenarios: Scenarios): ScenarioName {
  const name = new URLSearchParams(location.search).get("scenario") ?? "";
  return name in scenarios ? (name as ScenarioName) : "home";
}

/** Switches the pretend app to another state. Never part of the real app. */
export function ScenarioMenu({ scenarios, name }: { scenarios: Scenarios; name: ScenarioName }) {
  const show = (next: string) => {
    const { route } = scenarios[next as ScenarioName];
    location.assign(`?scenario=${next}#${route}`);
  };
  return (
    <select aria-label="Mock state" value={name} onChange={(event) => show(event.target.value)}>
      {Object.entries(scenarios).map(([key, { about }]) => (
        <option key={key} value={key}>{key}: {about}</option>
      ))}
    </select>
  );
}
