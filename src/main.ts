import { mount } from 'svelte';
import './app.css';
import App from './App.svelte';

// Desktop chrome only: WebKitGTK's default context menu exposes Reload,
// Back/Forward and Inspect Element. Block it everywhere at the capture phase.
window.addEventListener(
  'contextmenu',
  (event) => {
    event.preventDefault();
    event.stopPropagation();
  },
  { capture: true },
);

const app = mount(App, { target: document.getElementById('app')! });

export default app;
