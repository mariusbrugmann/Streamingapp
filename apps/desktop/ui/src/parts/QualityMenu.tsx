import type { Quality, QualityOption } from "@app/client";
import { qualityName } from "../format.ts";
import { Menu } from "./Menu.tsx";

export function QualityMenu({ quality, options, choose, onOpen }: {
  quality: Quality;
  options: QualityOption[];
  choose: (quality: Quality) => void;
  onOpen: (open: boolean) => void;
}) {
  return (
    <Menu
      label="Quality"
      value={qualityName(quality)}
      groups={[{ items: options.map(({ value, available, reason }) => ({
        key: String(value),
        name: qualityName(value),
        chosen: value === quality,
        off: !available,
        note: available ? null : reason,
      })) }]}
      choose={(key) => {
        const option = options.find(({ value }) => String(value) === key);
        if (option) choose(option.value);
      }}
      onOpen={onOpen}
    />
  );
}
