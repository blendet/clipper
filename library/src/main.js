import { mount } from "svelte";
import "./app.css";
import App from "./App.svelte";

// No browser context menu or text selection in an app window, except in inputs.
document.addEventListener("contextmenu", (e) => {
  if (!(e.target instanceof HTMLInputElement)) e.preventDefault();
});

export default mount(App, { target: document.getElementById("app") });
