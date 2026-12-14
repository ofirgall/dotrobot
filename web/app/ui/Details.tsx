import type { JSX, ParentProps } from "solid-js";

/** The details pane of a list: a title, then label/value rows. */
export function Details(props: ParentProps<{ title: JSX.Element; subtitle?: JSX.Element }>) {
  return (
    <article class="details">
      <header>
        <h2>{props.title}</h2>
        {props.subtitle && <p class="muted">{props.subtitle}</p>}
      </header>
      <dl>{props.children}</dl>
    </article>
  );
}

export function Field(props: ParentProps<{ label: string }>) {
  return (
    <>
      <dt>{props.label}</dt>
      <dd>{props.children}</dd>
    </>
  );
}
