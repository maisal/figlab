import { render } from "preact";
import { App } from "./app";
import "./style.css";

const app = document.querySelector<HTMLElement>("#app");
if (app) render(<App />, app);
