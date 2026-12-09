/** Holds the view's place for the moment its code loads, so the page does not jump: three quiet week rows. */
export function ViewLoading() {
  return (
    <div className="min-h-[60vh] space-y-2 pt-14" aria-busy="true">
      {[0, 1, 2].map((row) => (
        <div key={row} className="h-28 rounded-ui-lg bg-fill-1" />
      ))}
    </div>
  );
}
