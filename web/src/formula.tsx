// Typeset the simple powers and numbered parameters in the built-in models.
// The exact command-language expression is always available just below it.
export function Formula({ body }: { body: string }) {
  const parts = body.match(/\^(?:\d+|[a-zA-Z]+)|[a-zA-Z]+\d*|./gu) ?? [];
  return (
    <div class="formula" aria-hidden="true">
      {parts.map((part, i) => {
        if (part.startsWith("^")) return <sup key={i}>{part.slice(1)}</sup>;
        if (part === "*") return " · ";
        if (part === "-") return "−";
        const pair = /^([a-zA-Z]+)(\d*)$/.exec(part);
        if (!pair || ["exp", "ln", "sin", "voigtpeak"].includes(part))
          return part;
        return (
          <span key={i}>
            <i>{pair[1]}</i>
            {pair[2] && <sub>{pair[2]}</sub>}
          </span>
        );
      })}
    </div>
  );
}
