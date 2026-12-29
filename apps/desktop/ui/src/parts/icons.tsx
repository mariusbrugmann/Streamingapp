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
  close: "M6.4 5 12 10.6 17.6 5 19 6.4 13.4 12l5.6 5.6-1.4 1.4-5.6-5.6L6.4 19 5 17.6l5.6-5.6L5 6.4z",
  left: "M15.4 5 17 6.6 11.6 12l5.4 5.4-1.6 1.6-7-7z",
  right: "M8.6 5 7 6.6l5.4 5.4L7 17.4 8.6 19l7-7z",
  open: "M5 8.6 6.6 7l5.4 5.4L17.4 7 19 8.6l-7 7z",
  more: "M4 10h4v4H4zM10 10h4v4h-4zM16 10h4v4h-4z",
  sources: "M4 6h16v2H4zM4 11h16v2H4zM4 16h10v2H4z",
};

export function Icon({ name }: { name: keyof typeof PATHS }) {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true"><path d={PATHS[name]} /></svg>
  );
}
