const PATHS = {
  play: "M7 4v16l13-8z",
  pause: "M6 4h4v16H6zM14 4h4v16h-4z",
  previous: "M6 5h2v14H6zM20 5v14L9 12z",
  next: "M16 5h2v14h-2zM4 5v14l11-7z",
  back: "M12 4V1L6 6l6 5V7a6 6 0 1 1-6 6H4a8 8 0 1 0 8-9z",
  ahead: "M12 4V1l6 5-6 5V7a6 6 0 1 0 6 6h2a8 8 0 1 1-8-9z",
  sound: "M3 9v6h4l6 5V4L7 9zM16 8a5 5 0 0 1 0 8v-2a3 3 0 0 0 0-4z",
  muted: "M3 9v6h4l6 5V4L7 9zM16 9l2 2 2-2 1 1-2 2 2 2-1 1-2-2-2 2-1-1 2-2-2-2z",
  fullscreen: "M4 4h6v2H6v4H4zM14 4h6v6h-2V6h-4zM4 14h2v4h4v2H4zM18 14h2v6h-6v-2h4z",
  window: "M8 4h2v6H4V8h4zM14 4h2v4h4v2h-6zM4 14h6v6H8v-4H4zM14 14h6v2h-4v4h-2z",
};

export function Icon({ name }: { name: keyof typeof PATHS }) {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true"><path d={PATHS[name]} /></svg>
  );
}
