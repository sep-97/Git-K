import { ToolDialog } from './RepositoryTools';

export type Preferences = {
  theme: 'dark' | 'light' | 'system';
  wrap: boolean;
  font: 'compact' | 'standard' | 'large';
  activity: 'compact' | 'standard' | 'tall';
  startExpanded: boolean;
  statusBar: boolean;
};

export const defaultPreferences: Preferences = { theme: 'dark', wrap: false, font: 'standard', activity: 'standard', startExpanded: true, statusBar: true };

export function readPreferences(): Preferences {
  try { return { ...defaultPreferences, ...JSON.parse(localStorage.getItem('git-k.preferences') ?? '{}') }; }
  catch { return defaultPreferences; }
}

export function PreferencesDialog({ preferences, onChange, onClose }: {
  preferences: Preferences; onChange: (value: Preferences) => void; onClose: () => void;
}) {
  return <ToolDialog title="Preferences" onClose={onClose}>
    <fieldset className="tool-form">
      <legend>Appearance</legend>
      <label className="tool-field">Theme<select aria-label="Theme" value={preferences.theme}
        onChange={event => onChange({ ...preferences, theme: event.target.value as Preferences['theme'] })}>
        <option value="system">Follow system</option><option value="dark">Dark</option><option value="light">Light</option>
      </select></label>
    </fieldset>
    <fieldset className="tool-form">
      <legend>Diff and output</legend>
      <label className="tool-field">Font size<select value={preferences.font}
        onChange={event => onChange({ ...preferences, font: event.target.value as Preferences['font'] })}>
        <option value="compact">Compact</option><option value="standard">Standard</option><option value="large">Large</option>
      </select></label>
      <label className="tool-checkbox"><input type="checkbox" checked={preferences.wrap}
        onChange={event => onChange({ ...preferences, wrap: event.target.checked })}/> Wrap long lines</label>
    </fieldset>
    <fieldset className="tool-form">
      <legend>Action history and status</legend>
      <label className="tool-field">Action history height<select value={preferences.activity}
        onChange={event => onChange({ ...preferences, activity: event.target.value as Preferences['activity'] })}>
        <option value="compact">Compact</option><option value="standard">Standard</option><option value="tall">Tall</option>
      </select></label>
      <label className="tool-checkbox"><input type="checkbox" checked={preferences.startExpanded}
        onChange={event => onChange({ ...preferences, startExpanded: event.target.checked })}/> Open Action history on startup</label>
      <label className="tool-checkbox"><input type="checkbox" checked={preferences.statusBar}
        onChange={event => onChange({ ...preferences, statusBar: event.target.checked })}/> Show status bar</label>
    </fieldset>
    <button onClick={() => onChange(defaultPreferences)}>Restore defaults</button>
  </ToolDialog>;
}
