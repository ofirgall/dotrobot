import { Show } from "solid-js";
import { client } from "../lib/api.ts";
import { useNow } from "../lib/now.ts";
import { ageOf } from "../lib/time.ts";

/** "3 min ago", styled as stale when the data is stale or old, and said to be possibly out of date while the server is not reachable. */
export function AgeStamp(props: { fetchedAt: number; stale: boolean }) {
  const now = useNow();
  const offline = () => client.connection() === "closed";
  const age = () => ageOf(props, now());
  return (
    <span class="age" classList={{ stale: age().stale || offline() }} title="When this data was read">
      {age().text}
      <Show when={offline()}> (possibly out of date)</Show>
    </span>
  );
}
