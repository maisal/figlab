import { useSignal } from "@preact/signals";
import { useRef } from "preact/hooks";
import type { FunctionEntry } from "./language-messages";

type Browser = typeof import("./reference").Reference;

/** Load topic search and its styles only when the user opens Help. */
export function HelpButton({
  functions,
}: {
  functions?: readonly FunctionEntry[];
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const browser = useSignal<Browser | "error" | null>(null);
  const Topics = browser.value;

  async function open() {
    dialog.current?.showModal();
    try {
      const { Reference } = await import("./reference");
      if (dialog.current?.open) browser.value = Reference;
    } catch {
      if (dialog.current?.open) browser.value = "error";
    }
  }

  return (
    <>
      <button class="help" aria-haspopup="dialog" onClick={() => void open()}>
        Help
      </button>
      <dialog
        class="help-panel"
        aria-labelledby="help-title"
        ref={dialog}
        onClose={() => {
          if (!dialog.current?.open) browser.value = null;
        }}
      >
        <div class="help-bar">
          <h2 id="help-title">Help</h2>
          <button type="button" onClick={() => dialog.current?.close()}>
            Close
          </button>
        </div>
        {Topics === "error" ? (
          <p role="alert">
            Could not load help. Try the{" "}
            <a href="./reference.html" target="_blank" rel="noopener">
              public reference
            </a>
            .
          </p>
        ) : Topics ? (
          <Topics panel functions={functions} />
        ) : (
          <p role="status">Loading help…</p>
        )}
      </dialog>
    </>
  );
}
