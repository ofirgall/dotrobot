/** What a panel that is not built yet shows in place of its content. */
export function NotBuiltYet(props: { title: string }) {
  return (
    <section class="panel">
      <h1>{props.title}</h1>
      <p class="muted">This view is not available yet.</p>
    </section>
  );
}
