# Component specifications

Each theme below includes a focused specification for every component in Graphical's preview catalog. Specifications combine the preview's resolved values with anatomy, geometry, state, and composition rules. Authored refinements are part of the target, not optional suggestions. Read the relevant files when building individual components; read every entry when setting up the full library.

Both setup choices include all specifications. When the full library is selected, components/graphical/ also contains the actual preview components, their shared styling runtime, styles.css, and the current theme.ts snapshot. Use that implementation directly and follow the component setup in base-ui.md; specifications explain and verify it, not replace it. The theme-and-skills choice includes no component source or component dependency installation; build or style components as needed. Follow the selected setup in GUI.md when present.

For a full installation, track every component below as implemented, reused and verified, or blocked with a concrete reason, and provide its import path. Also check the receiving version's [official Base UI catalog](https://base-ui.com/llms.txt) for supported additions; disclose components without a Graphical preview specification instead of claiming a verified visual match. Utility providers and hooks are integration tools, not standalone visual components.

Preserve the supplied assets and resolved styles. Free fallbacks can change appearance and must be disclosed. Honor the receiving app's dependency and review policies; only claim visual parity for what was actually verified.

## SecondBrain

[Theme foundations](themes/secondbrain.md) · [Effective assignment tables](themes/secondbrain-components.md)

- [Accordion](components/secondbrain/accordion.md)
- [Alert dialog](components/secondbrain/alert-dialog.md)
- [Autocomplete](components/secondbrain/autocomplete.md)
- [Avatar](components/secondbrain/avatar.md)
- [Button](components/secondbrain/button.md)
- [Checkbox](components/secondbrain/checkbox.md)
- [Checkbox group](components/secondbrain/checkbox-group.md)
- [Collapsible](components/secondbrain/collapsible.md)
- [Combobox](components/secondbrain/combobox.md)
- [Context menu](components/secondbrain/context-menu.md)
- [Dialog](components/secondbrain/dialog.md)
- [Drawer](components/secondbrain/drawer.md)
- [Field](components/secondbrain/field.md)
- [Fieldset](components/secondbrain/fieldset.md)
- [Form](components/secondbrain/form.md)
- [Menu](components/secondbrain/menu.md)
- [Menubar](components/secondbrain/menubar.md)
- [Meter](components/secondbrain/meter.md)
- [Navigation menu](components/secondbrain/navigation-menu.md)
- [Number field](components/secondbrain/number-field.md)
- [OTP field](components/secondbrain/otp-field.md)
- [Popover](components/secondbrain/popover.md)
- [Preview card](components/secondbrain/preview-card.md)
- [Progress](components/secondbrain/progress.md)
- [Radio](components/secondbrain/radio.md)
- [Radio group](components/secondbrain/radio-group.md)
- [Scroll area](components/secondbrain/scroll-area.md)
- [Select](components/secondbrain/select.md)
- [Separator](components/secondbrain/separator.md)
- [Slider](components/secondbrain/slider.md)
- [Switch](components/secondbrain/switch.md)
- [Tabs](components/secondbrain/tabs.md)
- [Text field](components/secondbrain/input.md)
- [Toast](components/secondbrain/toast.md)
- [Toggle](components/secondbrain/toggle.md)
- [Toggle group](components/secondbrain/toggle-group.md)
- [Toolbar](components/secondbrain/toolbar.md)
- [Tooltip](components/secondbrain/tooltip.md)
