import { App, applyDocumentTheme, applyHostStyleVariables } from '@modelcontextprotocol/ext-apps/app-with-deps';
import { startExplorer } from './ui.js';

const app = new App({name:'Beale Research',version:'0.1.0'}, {}, {autoResize:false});
app.onhostcontextchanged = context => {
  if (context.theme) applyDocumentTheme(context.theme);
  if (context.styles?.variables) applyHostStyleVariables(context.styles.variables);
};
app.onerror = () => { const status = document.getElementById('connection'); if (status) status.textContent = 'The plugin connection was interrupted. Reopen Beale from the sidebar.'; };
try {
  await app.connect();
  const context = app.getHostContext();
  if (context?.theme) applyDocumentTheme(context.theme);
  if (context?.styles?.variables) applyHostStyleVariables(context.styles.variables);
  const explorer = startExplorer({call:(name,args) => app.callServerTool({name,arguments:args})});
  app.onteardown = () => { explorer.dispose(); return {}; };
} catch {
  const status = document.getElementById('connection');
  if (status) status.textContent = 'Could not connect to the plugin host. Close this view and reopen Beale from the sidebar.';
}
