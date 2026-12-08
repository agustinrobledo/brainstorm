# GUI — SecondBrain design language

This guide and the accompanying skills explain how to use the theme. In a theme download, this file also holds the saved theme: the **Theme values** sections are readable, editable JSON and can restore the theme in Graphical. The `gui/` references describe component structure, behavior, and resolved styles; `skills/` contains workflows for using them. The full-component selection also includes Graphical’s actual themed component source and runtime. The default theme-and-skills selection includes guidance only and adds no runtime source or dependencies.

## Start here

Keep `GUI.md` and `gui/` at the project root. The install command puts the skills in `.agents/skills/`; for a ZIP, copy the folders from `skills/` there, preserving existing files and local edits. Add this pointer to the project’s active agent instructions without replacing them: “For UI work, follow GUI.md and use the current theme with graphical-ui. Follow the workflow guidance in GUI.md for imports, editor changes, conversion, or audits.” Agents with other conventions can read these files directly.

**Embedded editor import:** when the supplied installation prompt invokes `graphical-import`, that skill owns the complete initial fit-and-convert workflow and its brief verification. The prompt already authorizes converting the app’s styles onto Graphical’s system; do not ask the scope question below again or invoke `graphical-convert`, `graphical-audit`, or `graphical-cleanup` as extra installation stages. Keep its analysis, source rewrites, project files, and development-only editor integration. Later editor change batches, theme changes, and package updates use `graphical-adopt`. Registering these skills makes them available; it does not run them.

For a separate supplied-theme setup, inspect the app’s styling, shared components, and consumers before making changes. Honor the selected setup recorded below and any scope the user already gave. Otherwise ask once: **“How would you like to apply this theme?”**

- **Convert the whole app:** update shared components and their usage across screens.
- **Convert selected areas:** establish the pages or components and contain shared changes using the app’s existing mechanisms.
- **Keep the current UI:** install the guidance and instruction pointer, then stop without changing styles or runtime dependencies.

Wait for a missing scope choice before changing application styles. A component request does not authorize whole-app conversion. These rules apply equally to prompt, terminal, and ZIP setup.

## Apply the theme

Use `graphical-convert` for existing UI, including its shadcn mapping when relevant. Use `graphical-ui` for new UI and future interface edits, even when the user does not mention Graphical. New screens use the current design system by default.

Implement the chosen scope in the app’s existing styling system and shared components. Use the theme values, [foundations](gui/foundations.md), and each relevant [component specification](gui/components.md). Preserve authored component edits across parts, variants, sizes, states, modes, and portals. Global tokens alone do not complete conversion; an approximate preset or unchanged library defaults do not replace the supplied specifications.

Preserve content, behavior, routing, public component APIs, and intentional local customizations. After deliberate customization, the app’s active definitions take precedence over this downloaded snapshot. In an imported app, use the active theme in `graphical/project.json`, its theme document under `graphical/themes/`, the role map, and actual source consumers; the guidance is not a competing preset. Preserve dependency versions, ranges, overrides, and lockfiles. Add only missing packages using the project’s package manager and version policy; verify APIs against installed versions and report incompatibilities instead of silently migrating dependencies.

### Set up all Base UI components

An explicit request for all Base UI components, including a recorded selection below, authorizes theme conversion, asset setup, and reusable modules across the existing app. Proceed without another scope question, honoring any narrower scope already supplied.

Integrate the bundled Graphical components and theme runtime; use their actual source rather than reconstructing the library from specifications. Import the bundled stylesheet, connect the theme provider to the supplied document and the app’s active color mode, and expose usable component imports. Reuse or adapt compatible existing shared components without discarding their public APIs or behavior. Use the [component specifications](gui/components.md) to verify the selected edits and [Base UI guidance](gui/base-ui.md) for integration. Check the receiving version’s [official catalog](https://base-ui.com/llms.txt) for additional primitives; use the same foundations where source is not supplied and disclose that coverage gap. Installing source files or dependencies alone does not complete setup until the components and existing app use the selected theme.

The source lives in `components/graphical/`. Import components, `GraphicalProvider`, and `theme` through its `index.ts`; `theme.ts` contains the captured document with the user’s component customizations. Import `components/graphical/styles.css` once at the framework’s supported stylesheet entry. Wrap the intended scope with `GraphicalProvider document={theme} colorMode={colorMode}`, using the app’s real light/dark state. Keep the bundled shared runtime with the components so their resolver, motion, and portal behavior remain connected. Configure the selected icons with `IconRendererProvider` under [Base UI integration](gui/base-ui.md), and fonts with the app’s loader; artwork and font files are not included. Do not silently leave Lucide active when a different free pack was selected.

Add only missing `@base-ui/react`, `motion`, and `lucide-react` packages required by the bundled source, using the receiving project’s package manager and version policy. Preserve its installed framework, React, dependency ranges, overrides, and lockfile decisions. Adapt source to supported APIs or report concrete incompatibilities; do not silently replace package versions. Install the selected fonts and icon pack separately under the asset instructions below. Guidance-only installation adds none of these runtime dependencies.

Before running an install command, check the receiving app’s installed APIs and dependency constraints. The supplied runtime uses React 19 context/provider and ref APIs and is verified against Base UI 1.7; this is a compatibility baseline, not a version-pinning requirement. Existing React 18 apps need compatible context/provider and ref-forwarding adaptations, or a concrete blocker report. Never upgrade existing dependencies automatically to make the source work.

## Rules for UI work

- Locate the active theme, mode, shared components, and nearby patterns first. Use existing tokens or verified aliases; report missing choices instead of inventing theme values. Keep named references at use sites and literals in token definitions. Typography includes family, weight, size, line height, and letter spacing.
- Reuse components and variants, then compose available primitives. New components fill missing capabilities using existing tokens. Consolidate equivalent roles without changing established values unless requested.
- Keep interfaces minimal: build what was requested, with useful titles, content, and actions. Ask whether each element and line of copy should exist before styling or wording it; no unrequested features, decorative eyebrows, filler subtitles, slogans, or redundant explanations. Default wrapping text to `text-wrap: pretty`.
- Trace changes from their owning definition to actual consumers, including inherited text, compiled utilities, responsive conditions, states, modes, and portals. A changed global token does not prove every consumer uses it. Equal values can serve different semantic roles; preserve those distinctions and foreground/background relationships.
- Ordinary simplification of an already adopted UI preserves established values and relationships while reducing duplicate ownership. The explicit `graphical-import` workflow instead fits the app’s values to Graphical’s scales and converts source as its own references specify. Do not use either workflow’s rules to silently change the other’s scope.
- Treat grid tracks, breakpoints, content widths, aspect ratios, and positioning as structural choices. Preserve meaningful data encodings and external widgets in context.
- Preserve keyboard focus, labels, form values, interaction states, and theme propagation into portals. Use composed box shadows for edges with zero native border width, retaining opacity and the theme’s stroke placement.
- Fonts and icon artwork are acquired separately. Follow the selected assets and official links below. Preserve font names, weights, fallback stacks, and icon style/weight. Use licensed files when supplied; ask for missing files or their location before a fallback decision, honoring an existing answer. Use the documented free fallback only for unavailable paid selections, disclose substitutions, and explain how to restore licensed assets. System fonts need no download; report unresolved or gated sources without silently substituting.

## Verify and hand off

Finish a `graphical-convert` implementation with its scoped `graphical-audit` repair pass, finding and fixing gaps within the agreed scope; this does not add an audit to `graphical-import` or `graphical-adopt`. Report each component as converted, already matches, intentionally preserved, or blocked, with evidence or a reason. For full library setup, also list module import paths and catalog coverage. Report actual checks, substitutions, and remaining gaps; source inspection alone does not establish rendered equivalence. Follow the receiving project’s testing and browser-review policy. A small edit does not trigger an app-wide audit. Skill files can be read directly from `.agents/skills/` (or `skills/` in the ZIP) when the agent does not discover them automatically.

## Focused references

| Need                                                   | Read                                                                      |
| ------------------------------------------------------ | ------------------------------------------------------------------------- |
| Token ownership, aliases, and deliberate theme changes | [Theme contract](gui/theme-contract.md)                                   |
| Hierarchy, composition, navigation, and controls       | [Interface judgment](gui/interface-judgment.md)                           |
| Colors, typography, spacing, effects, and motion       | [Foundations](gui/foundations.md)                                         |
| Asset installation and licensed fallbacks              | [Font and icon setup](gui/assets.md)                                      |
| Component anatomy, assignments, states, and modes      | [Component specifications](gui/components.md)                             |
| Primitives and existing libraries                      | [Base UI](gui/base-ui.md) · [Custom components](gui/custom-components.md) |
| Resolved CSS variables and component assignments       | [Theme references](gui/themes.md)                                         |
| Proportional checks                                    | [Verification](gui/verification.md)                                       |

| Task                                    | Skill               |
| --------------------------------------- | ------------------- |
| Build or edit UI with the current theme | `graphical-ui`      |
| Apply this theme to existing UI         | `graphical-convert` |
| Find and repair theme drift             | `graphical-audit`   |
| Import and convert an existing app with the embedded editor package | `graphical-import`, when supplied |
| Apply editor change batches, switch imported themes, or update the package | `graphical-adopt`, when supplied |
| Preview optional consolidation of an existing app’s style values | `graphical-cleanup` |

`graphical-cleanup` is optional research, separate from installation and conversion. It produces a local before/after analysis page using the app’s existing values; it does not apply cleanup or replace them with this download’s preset values.

## Fonts and icons

Follow [asset installation](gui/assets.md) when implementing this theme. Download and configure the selected free assets from their official sources; no font files or icon artwork are bundled. Weights below are the authored requests: load matching static faces or a variable range and report any unavailable weight. Register the exact family aliases below, or map the role tokens to the loader’s actual family.

| Selected font | Roles | Weights | Family stack | Setup |
| --- | --- | --- | --- | --- |
| <code>Timeless Grotesk</code> (free) | display, body, data | 400, 500, 600 | <code>"Timeless Grotesk", sans-serif</code> | Download and load [Timeless Grotesk](https://timeless.co/type) in the app. Use the vendor’s Grotesk cut; if using Timeless Sans variable files, pin STYL to 0, with ital 0 for upright or 100 for required italic faces. |

### Icons

Selected: [Phosphor](https://github.com/phosphor-icons/react), outlined. Install and wire the selected free pack (React: <code>@phosphor-icons/react</code>); reuse it if already installed. Use the official adapter for other frameworks.

Preserve icon size, color, weight, style, and accessible names. Match the selected style only where the pack supports it; Lucide’s official pack supplies outlines, so report a filled-style gap rather than claiming exact filled artwork. Keep existing package versions and add only missing packages using the receiving project’s package manager.

## Theme values

These sections contain the complete saved theme: both color modes, foundation values, and authored component edits. Import this GUI.md from Theme → Edit → Import theme to restore it. Shared palette catalogs and editor preferences are not part of the theme.

Lengths are pixels, letter spacing is em, motion durations are milliseconds, and opacity values are percentages. Text sizes, line heights, spacing, and radii render at the nearest whole pixel; the saved precision below preserves editing values. Color translucency defaults to 20% when omitted. Component edits use named tokens; the companion component specifications resolve inherited styles and behavior.

<!-- graphical-theme:start -->

### Identity

```json
{
  "format": "graphical-theme",
  "version": 1,
  "preset": "atlas",
  "schemaVersion": 2,
  "name": "SecondBrain"
}
```

### Colors

```json
{
  "colors": {
    "dark": {
      "error": "#fc032d",
      "color-1": "#ff6fff",
      "color-2": "#085e55",
      "color-3": "#e9d5ff",
      "color-4": "#ffce9d",
      "success": "#00906c",
      "warning": "#ffea00",
      "neutral-1": "#000000",
      "neutral-2": "#1c2026",
      "neutral-3": "#272b31",
      "neutral-4": "#393e43",
      "neutral-5": "#52575d",
      "neutral-6": "#7e848a",
      "neutral-7": "#a6acb3",
      "neutral-8": "#cad0d7",
      "neutral-9": "#f3f4f6",
      "neutral-10": "#ffffff"
    },
    "light": {
      "error": "#fc032d",
      "color-1": "#ff6fff",
      "color-2": "#085e55",
      "color-3": "#e9d5ff",
      "color-4": "#ffce9d",
      "success": "#00906c",
      "warning": "#ffea00",
      "neutral-1": "#ffffff",
      "neutral-2": "#fbfbfc",
      "neutral-3": "#f3f4f6",
      "neutral-4": "#e5e7eb",
      "neutral-5": "#c8ced5",
      "neutral-6": "#9ca2a9",
      "neutral-7": "#787e84",
      "neutral-8": "#51565c",
      "neutral-9": "#2f3439",
      "neutral-10": "#000000"
    }
  },
  "primaryForeground": { "light": "neutral-2", "dark": "neutral-2" },
  "primaryActionColor": "color-1",
  "neutralTone": "cool",
  "colorEmphasis": 38.48,
  "keyColorPalette": [
    "#ff5a00",
    "#ff9800",
    "#cf9148",
    "#d4b441",
    "#ffea00",
    "#abff5a",
    "#6dcc00",
    "#00c853",
    "#00906c",
    "#085e55",
    "#00b7c4",
    "#00e1f3",
    "#00afe8",
    "#0088ff",
    "#07376b",
    "#242424",
    "#5151fc",
    "#5100c0",
    "#a34cf3",
    "#e82cf2",
    "#ff6fff",
    "#ffc0ff",
    "#ff2c9c",
    "#ff2863",
    "#fc032d"
  ]
}
```

### Typography

```json
{
  "fonts": {
    "body": {
      "family": "\"Timeless Grotesk\", sans-serif",
      "weights": { "heavy": 600, "medium": 500, "regular": 400 }
    },
    "display": {
      "family": "\"Timeless Grotesk\", sans-serif",
      "weights": { "heavy": 600, "medium": 500, "regular": 400 }
    },
    "data": {
      "family": "\"Timeless Grotesk\", sans-serif",
      "weights": { "heavy": 600, "medium": 500, "regular": 400 }
    }
  },
  "text": {
    "l": { "size": 26.226804123711343, "lineHeight": 34.96907216494846 },
    "m": { "size": 17.48453608247423, "lineHeight": 26.226804123711343 },
    "s": { "size": 15.298969072164951, "lineHeight": 21.855670103092784 },
    "xl": { "size": 39.34020618556701, "lineHeight": 43.71134020618557 },
    "xs": { "size": 13.113402061855671, "lineHeight": 17.48453608247423 },
    "xxl": { "size": 52.453608247422686, "lineHeight": 56.82474226804124 },
    "xxs": { "size": 10.927835051546392, "lineHeight": 15.298969072164951 }
  },
  "letterSpacing": { "l": 0.01, "m": 0, "s": -0.01, "xl": 0.02, "xs": -0.02 }
}
```

### Spacing and corners

```json
{
  "spacing": {
    "l": 31.058057514921323,
    "m": 20.705371676614217,
    "s": 15.529028757460662,
    "xl": 41.41074335322843,
    "xs": 10.352685838307108,
    "xxl": 62.116115029842646,
    "xxs": 5.176342919153554,
    "zero": 0
  },
  "radius": {
    "l": 17.76,
    "m": 11.08,
    "s": 7.08,
    "xl": 28.44,
    "xs": 3.54,
    "full": 9999,
    "zero": 0
  },
  "buttonRadius": "s"
}
```

### Borders and effects

```json
{
  "border": { "l": 0, "m": 0, "s": 0, "none": 0 },
  "shadows": {
    "l": {
      "x": 0,
      "y": 16,
      "blur": 48,
      "color": { "dark": "neutral-1", "light": "neutral-10" },
      "spread": 0,
      "opacity": 0
    },
    "m": {
      "x": 0,
      "y": 8,
      "blur": 24,
      "color": { "dark": "neutral-1", "light": "neutral-10" },
      "spread": 0,
      "opacity": 12
    },
    "s": {
      "x": 0,
      "y": 2,
      "blur": 4,
      "color": { "dark": "neutral-1", "light": "neutral-10" },
      "spread": 0,
      "opacity": 0
    }
  }
}
```

### Motion

```json
{
  "animation": {
    "large": { "easing": [ 0.22, 1, 0.36, 1 ], "duration": 360 },
    "easing": [ 0.16, 1, 0.3, 1 ],
    "duration": 200,
    "popupScale": 0.96,
    "pressDistance": 1
  }
}
```

### Icons

Package weight: **Regular**. The iconWeight value below preserves Graphical’s setting.

```json
{ "iconFamily": "Phosphor", "iconStyle": "outlined", "iconWeight": 400 }
```

### Other settings

```json
{
  "adjustmentBaseline": {
    "text": {
      "l": { "size": 24, "lineHeight": 32 },
      "m": { "size": 16, "lineHeight": 24 },
      "s": { "size": 14, "lineHeight": 20 },
      "xl": { "size": 36, "lineHeight": 40 },
      "xs": { "size": 12, "lineHeight": 16 },
      "xxl": { "size": 48, "lineHeight": 52 },
      "xxs": { "size": 10, "lineHeight": 14 }
    },
    "textM": 16,
    "spacing": {
      "l": 24,
      "m": 16,
      "s": 12,
      "xl": 32,
      "xs": 8,
      "xxl": 48,
      "xxs": 4,
      "zero": 0
    },
    "version": 1,
    "character": {
      "border": { "l": 0, "m": 0, "s": 0, "none": 0 },
      "radius": {
        "l": 17.84,
        "m": 12.16,
        "s": 8.16,
        "xl": 27.52,
        "xs": 4.08,
        "full": 9999,
        "zero": 0
      },
      "profile": "atlas",
      "weights": {
        "body": { "heavy": 600, "medium": 500, "regular": 400 },
        "data": { "heavy": 600, "medium": 500, "regular": 400 },
        "display": { "heavy": 600, "medium": 500, "regular": 400 }
      },
      "buttonRadius": "s",
      "colorEmphasis": 52
    }
  }
}
```

### Component edits

```json
{
  "componentTokens": {
    "button:ghost:rest": { "paddingX": "l", "paddingTop": "s", "paddingBottom": "s" },
    "button:danger:rest": { "paddingX": "l", "paddingTop": "s", "paddingBottom": "s" },
    "input:default:rest": {
      "paddingX": "m",
      "background": "neutral-3",
      "paddingTop": "s",
      "paddingBottom": "s"
    },
    "button:outline:rest": { "paddingX": "l", "paddingTop": "s", "paddingBottom": "s" },
    "button:primary:rest": { "paddingX": "l", "paddingTop": "s", "paddingBottom": "s" },
    "select:default:rest": {
      "paddingX": "m",
      "background": "neutral-3",
      "paddingTop": "s",
      "paddingBottom": "s"
    },
    "button:secondary:rest": { "paddingX": "l", "paddingTop": "s", "paddingBottom": "s" },
    "combobox:default:rest": {
      "paddingX": "m",
      "background": "neutral-3",
      "paddingTop": "s",
      "paddingBottom": "s"
    },
    "menu:default:part:option:rest": {
      "paddingX": "xs",
      "paddingTop": "xs",
      "paddingLeft": "xs",
      "paddingRight": "xs",
      "paddingBottom": "xs"
    },
    "slider:default:part:thumb:rest": { "controlSize": "l" },
    "slider:default:part:track:rest": { "controlSize": "xl" },
    "switch:default:part:control:rest": { "controlSize": "xl" },
    "combobox:default:part:option:rest": {
      "paddingX": "xs",
      "paddingTop": "xs",
      "paddingLeft": "xs",
      "paddingRight": "xs",
      "paddingBottom": "xs"
    },
    "menu:default:part:option:selected": {
      "paddingX": "xs",
      "paddingTop": "xs",
      "paddingLeft": "xs",
      "paddingRight": "xs",
      "paddingBottom": "xs"
    },
    "otp-field:default:part:input:rest": {
      "paddingX": "s",
      "paddingTop": "xs",
      "paddingLeft": "s",
      "paddingRight": "s",
      "paddingBottom": "xs"
    },
    "checkbox:default:part:control:rest": { "controlSize": "l" },
    "autocomplete:default:part:input:rest": {
      "paddingX": "s",
      "paddingTop": "s",
      "paddingLeft": "s",
      "paddingRight": "s",
      "paddingBottom": "s"
    },
    "autocomplete:default:part:option:rest": {
      "paddingX": "xs",
      "paddingTop": "xs",
      "paddingLeft": "xs",
      "paddingRight": "xs",
      "paddingBottom": "xs"
    },
    "combobox:default:part:option:selected": {
      "paddingX": "xs",
      "paddingTop": "xs",
      "paddingLeft": "xs",
      "paddingRight": "xs",
      "paddingBottom": "xs"
    },
    "autocomplete:default:part:popover:rest": { "radius": "s" },
    "autocomplete:default:part:option:selected": {
      "paddingX": "xs",
      "paddingTop": "xs",
      "paddingLeft": "xs",
      "paddingRight": "xs",
      "paddingBottom": "xs"
    }
  },
  "componentVariants": {}
}
```

<!-- graphical-theme:end -->
