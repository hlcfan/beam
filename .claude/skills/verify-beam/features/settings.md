# Appearance and settings

The user picks a theme, a light or dark mode, and editor options such as font size. Choices persist in `app-settings.toml`.

## Sub-features

- `theme-select` applies a named theme from the menu bar.
- `settings-open` opens the Settings dialog, which has three sections: `Appearance`, `Editor`, `Update`.
- `settings-font-size` changes font size (`Appearance`; `font_size` = `small | medium | large`).
- `settings-soft-wrap` toggles `Editor soft wrap` (`Editor`; `wrap_body_editor` = `true | false`).
- `settings-wrapping-indent` picks `Same` or `None` (`Editor`; `wrapping_indent` = `same | none`).
- `settings-auto-format` toggles `Auto format response` (`Editor`; `auto_format_response`, default `true`).
- `settings-html-response` picks `HTML code` or the webview (`Editor`; `html_response_view` = `code | webview`).
- `settings-update-check` shows the installed version, the `Release channel` (`Normal release` or `Nightly`; `update_channel` = `release | nightly`), the available version, and `Update` and `Check for updates` buttons (`Update`).

## How to get to it (user POV)

- Menu bar: `beam > Theme > <name>`, `beam > Appearance > Light|Dark`, `beam > Settings`.
- Key: `Cmd-,` (`Ctrl-,` on other platforms).
- Palette: Cmd-P, type `Open Settings`, Return.
- Status bar `Settings` button (bottom left).

## Driving it with ax.sh

Preconditions:

- `doctor.sh` prints `READY`. `grep theme_name "$RUN/data/beam_local/app-settings.toml"` prints nothing (default theme).

- **Theme.** `cp "$RUN/data/beam_local/app-settings.toml" before.toml`, then `ax.sh menu beam Theme "Tokyo Night"`. Wait 1 s. `app-settings.toml` now contains `theme_name = "Tokyo Night"` (confirmed 2026-11-07).
- **Settings open (key).** `ax.sh key "," cmd`, wait 1 s, then `shot.sh`. The screenshot shows a `Settings` dialog with `Appearance`, `Editor`, `Update` sections, a `Theme` dropdown and a `Font size` dropdown (confirmed 2026-11-07).
- **Settings open (menu).** `ax.sh menu beam Settings`. Same dialog.
- **Close.** `ax.sh keycode 53` (Escape). The screenshot afterward shows no dialog (confirmed 2026-11-07). The `x` at the dialog's top right also closes it.
- **Sections.** With the dialog open, click `Editor` with `ax.sh leftclick 247 202` and `Update` with `ax.sh leftclick 253 240` (window-relative points; sections are not in the AX tree). Confirm each with `shot.sh`.
- **Soft wrap.** On `Editor`, `ax.sh leftclick 1039 161` (the switch at the top right). `diff` of `app-settings.toml` shows `wrap_body_editor = true` and a new `updated_at` (confirmed 2026-11-07).
- **Auto format response.** `ax.sh leftclick 1039 352`, with about 1 s since the previous click. `auto_format_response` flips from `true` to `false` (confirmed 2026-12-05).
- **Selects.** Click a select to open its option list, then click an option. Positions below are window points at the default `Medium` font size:

  | Select | Open at | Options | Setting |
  | --- | --- | --- | --- |
  | `Wrapping indent` (Editor) | `614 298` | `Same` `482 340`, `None` `482 370` | `wrapping_indent` |
  | `HTML response` (Editor) | `614 490` | `Webview` `494 531`, `HTML code` `494 562` | `html_response_view` |
  | `Font size` (Appearance) | `614 358` | `Small` `482 399`, `Medium` `482 430`, `Large` `483 460` | `font_size` |

  Each choice was confirmed by a diff of `app-settings.toml` (2026-12-05).
- **Theme combobox (Appearance).** `ax.sh leftclick 614 232` opens a list with a focused `Search themes...` field. `ax.sh key "Gruvbox Dark"`, then `ax.sh keycode 36`. `theme_name = "Gruvbox Dark"` is saved (confirmed 2026-12-05).
- **Update tab.** `Update` shows `Installed version`, the `Release channel` select, `Available version ... (up to date)`, a disabled `Update` button, and the note `This build cannot verify updates. Install an official release to enable updates.` on a debug build. Opening the tab triggers a network check. At `Large` font size the positions were: `Update` section `259 257`, `Release channel` select `566 300`, `Nightly` option `495 380`, `Check for updates` `622 362`. Picking `Nightly` saves `update_channel = "nightly"`, and the available version changes to a commit hash. `Check for updates` runs a check and leaves the `Update` button disabled (confirmed 2026-12-05).
- **Status bar button.** A single `ax.sh leftclick 70 786` opens the dialog. Do not double-click: the second click lands outside the dialog and dismisses it.
- **Close with X.** `ax.sh leftclick 1078 100`. Prove it with `ax.sh tree | grep -cE "Font size|AXButton Close"`, which prints `0` after the dialog closes.
- **Appearance.** `ax.sh menu beam Appearance Light` saves `theme_name = "Default Light"`.

Driven 2026-12-05: every item above, plus menu theme, Cmd-, and Escape. Evidence: `evidence/settings/`.

## Gotchas

- The settings file is under `beam_local/`, which is local state, not `beam/`.
- Theme names containing a comma would break `menu-items` output. Use the names printed by `ax.sh menu-items beam Theme`.
- `ax.sh tree` sometimes lists `AXPopUpButton Font size` and `AXButton Close` for this dialog and sometimes returns nothing (observed empty right after `Cmd-,`). Prove the dialog with a screenshot, not the tree, and do not rely on `ax.sh click Close`.
- **Never press `Update` on a build you care about.** It downloads and installs a release over the running binary. This debug build cannot verify updates, so the button is disabled; a build with `BEAM_UPDATE_PUBLIC_KEY` set could install. Verify installs only on a disposable copy.
- Selects (`Wrapping indent`, `HTML response`, `Font size`, `Release channel`) are dropdowns whose options are not in the AX tree. Open one with a click and read options from a screenshot.
- Changing `Font size` scales the whole UI, so every coordinate in this file moves. Set font size last, or take a new screenshot before the next click.
- A macOS system overlay (such as the brightness HUD) can appear in a screenshot. It is not Beam.
- A theme change is visible in a `shot.sh` screenshot, but the file is the proof.
