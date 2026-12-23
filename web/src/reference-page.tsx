import { render } from "preact";
import { Reference } from "./reference";
import "./reference-page.css";

const root = document.getElementById("reference");
if (root) render(<Reference />, root);
