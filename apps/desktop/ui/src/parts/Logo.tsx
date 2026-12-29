/** A play sign with the next one behind it. `logo.rs` draws the same for the window. */
export function Logo() {
  return (
    <svg className="logo" viewBox="0 0 64 64" aria-hidden="true">
      <path
        fill="var(--mark-behind)"
        d="M6.5 8.5A4 4 0 0 1 12.37 4.96L23.93 11.06L15.21 57.54L12.37 59.04A4 4 0 0 1 6.5 55.5z"
      />
      <path
        fill="var(--mark)"
        d="M27.11 12.74L56.87 28.46A4 4 0 0 1 56.87 35.54L19.1 55.49z"
      />
    </svg>
  );
}
