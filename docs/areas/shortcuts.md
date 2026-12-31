# OpenArchiStudio keyboard shortcuts

Keyboard shortcuts are application settings, not project settings: they live in `settings.json`, survive New/Open, and are never written into an `.arch` file.

## What can be assigned

A binding is one key with its modifiers (`Ctrl+D`, `Ctrl+Shift+D`, `Alt+F3`, `F8`) or a key alone (`W`, `M`). One action may have several bindings (up to 32), and all of them work. There are no sequences: a key runs its action as it goes down, and nothing waits for a second one. An action with no key is found by its name with Find (`Ctrl+F`), in its menu or in the toolbox.

Every action has a stable identifier:

- `cmd.<id>`: a core command (`cmd.move`, `cmd.wall`);
- `ui.<area>.<action>`: a window action (`ui.file.save_as`, `ui.view.home`);
- `legacy.<name>`: an old action with no core command behind it.

The label in the interface may be translated; the identifier never is. Files and settings store the identifier.

## Physical keys and layouts

Keys are read from the **physical key position**, not from the character produced by the active layout. Therefore:

- `Ctrl+D` on a US layout and `Ctrl+В` on a Russian layout are the same key;
- changing the layout while the window is open changes nothing;
- the interface shows the canonical form, followed in parentheses by what the interface language's keyboard layout prints on the same physical keys, when any differ: `Ctrl+Z (Ctrl+Y)` in German or Czech (QWERTZ), `W (Z)` in French (AZERTY), `Ctrl+; (Ctrl+Ñ)` in Spanish, `Ctrl+' (Ctrl+À)` in Italian, `Ctrl+; (Ctrl+Ç)` in Portuguese (Brazil) and `Ctrl+1 (Ctrl+Ă)` in Vietnamese;
- English and Chinese print the US keys, so their hints are the canonical form alone; a binding whose keys all print what the US layout prints never gets parentheses;
- Polish prints the US keys too, but each key's national letter lives on `AltGr`, so its hint names it: `Ctrl+A (AltGr+Ą)`, `Ctrl+Z (AltGr+Ż)`. That says where the letter is on the key, not that `Ctrl+A` types `ą`.

Modifiers are matched **exactly**: `Ctrl+D` and `Ctrl+Shift+D` are different bindings. Holding a key down does not repeat the command.

## Letters alone

A letter alone (`W` for Wall) runs its action while nothing is being typed. Digits and a unit make a typed length while a tool takes one, and a letter typed after them belongs to the length. In a text field the letters belong to the field; the chords assigned there still act: Save, Save As, Open, New, Find, Settings, Export PDF and Properties.

Ctrl+C, Ctrl+X and Ctrl+V stay the system's clipboard: a text field, the note editor and the view all copy, cut and paste with them, and they never type a letter.

## Where to edit them

Manage > Shortcuts, or `Ctrl+Shift+K`.

In the dialog:

- search by name, identifier, or binding;
- filters: All, Assigned, Without keys, Changed, Custom, and CantChanged. `Changed` means the action differs from its starting profile; `Custom` means bindings were added where the starting profile had none; `CantChanged` collects only actions that cannot be edited and already carry a binding. Actions that cannot be bound and have no binding are not listed at all;
- filter by category; the profile choice and Apply Profile sit in their own block below the filters, separated from them;
- each action has binding chips: click a chip to edit it, click the small `×` near its right edge to remove it, click `+` to add another. There are no vertical rules between chips; `+` follows the last chip;
- click a column heading to sort by that column; click it again to reverse the order. The arrow at the right of the heading shows the direction. The default is Category, ascending;
- Import…, Export…, and Help (Markdown)…;
- Apply writes the set to `settings.json`; Cancel or `Esc` rolls the changes back.

When a combination is already taken, the dialog reports the conflict and offers Replace, which removes it from the other action.

## Starting sets and presets

A **starting set** is a built-in set of bindings that comes from the code. A **preset** is a named
snapshot of a full set that the user keeps in `settings.json`. Presets are application settings: they
survive New/Open and are never written into a project.

### Starting sets

- **Archicad**: the starting set: Archicad's Windows keys for editing and navigation, letters alone among them, and the usual
  `Ctrl+S`, `Ctrl+O`, `Ctrl+N`, `Ctrl+F`, `Ctrl+Z`, `Ctrl+Shift+Z`, `Ctrl+,` and `Ctrl+P`.
- **Empty**: no bindings.

Both are read-only: they can be applied, but not renamed or deleted. **Custom** is a set the user changed.

Some of the Archicad set (the dialog lists all of it):

| Keys | Action |
| --- | --- |
| Ctrl+D / Ctrl+Shift+D | Move / copy |
| Ctrl+E / Ctrl+Shift+E | Rotate / rotate a copy |
| Ctrl+M / Ctrl+Shift+M | Mirror along a drawn line / mirror a copy |
| Ctrl+G / Ctrl+Shift+G | Group / ungroup |
| Ctrl+T | Edit the type, or show Properties if no type is available |
| Ctrl+Up / Ctrl+Down | Go up / down a story |
| F2 / F3 | Last floor plan / last 3D view |
| Shift+F3 / Ctrl+F3 | Perspective / axonometry of the default 3D view |
| F7 / F8 | Last section or elevation / last sheet |
| W / L / M / E | Wall / line / Measure / fly mode |
| G / J / K | Show guides / add a guide / clear the guides |

F2 returns to the plan even with a Navigator row selected. Use **Rename** in the row's context menu.
Projection changes use the same project setting as Properties. They can be undone.
The navigation keys follow [Archicad 27's navigation guide](https://help.graphisoft.com/AC/27/INT/_AC27_Help/030_Interaction/030_Interaction-2.htm).

The starting set also decides [the keys held while selecting](desktop.md#the-keys-held-while-selecting): Archicad's Shift, which adds and
takes away, for every set but Empty. In Modify with Quick Selection off, hold Space to pick by surface and
use Ctrl+Shift+Space (⌘+Shift+Space on macOS) to turn or flip the selection.

### Keyboard presets

The Keyboard Shortcuts dialog has a **Keyboard presets** block, apart from the filters. It lists the
two built-in sets under **Built-in** and the user's snapshots under **My presets**.

- **Save Current as Preset…** keeps the set being edited under a name. The name is trimmed, must not
  be empty and is at most 64 characters; it is unique among all presets, built-in ones included.
  Saving does not change the current set.
- **Apply Preset** replaces the set being edited. If that set has changes, the dialog asks first;
  **Cancel** or `Esc` rolls the whole dialog back, the applied preset included.
- **Apply Changes** is still what writes the set to `settings.json`. Presets themselves are saved as
  soon as they are created, renamed or deleted.
- **Rename Preset…** and **Delete Preset** work on the user's presets only. Deleting the active preset
  leaves the current set as it is and only drops its label.
- A preset is marked **active** while the set matches it and **modified** once a binding differs.
- Limits: 32 presets, 64 characters per name, 4,096 bindings in one preset, 8,192 bindings across
  all presets.

Applying a built-in set sets the starting set the Reset Action command returns to. A user's preset
keeps the starting set it was saved from.

## The `.bks` / `.txt` file format

UTF-8, optional BOM, LF or CRLF. A line starting with `#` is a comment. Blank lines are ignored. One line holds one binding.

```text
# OpenArchiStudio keyboard shortcuts
version = 2
profile = archicad

# Move
cmd.move = Ctrl+D
cmd.move = Alt+M

# Wall
cmd.wall = W
cmd.wall = Ctrl+Alt+W

# Door: physical D, captioned В on the Russian layout
cmd.door = Ctrl+В

# Save
cmd.save = Ctrl+S
ui.file.save_as = Ctrl+Shift+S

# Properties
ui.palette.properties = Ctrl+1

# Start page
ui.view.home = Alt+Home
```

Rules:

- `action` is an identifier or an English/localized name; the identifier wins;
- several bindings for one action are several lines with the same `action`;
- comma-separated lists are not supported: `Ctrl+,` is the Settings key;
- `+` joins a key and its modifiers; a letter alone is a key of its own, and letters in a row (`WA`) are refused as an unknown key;
- `Ctrl`/`Primary` is the platform's primary modifier (Ctrl on Windows/Linux, Cmd on macOS); `Cmd`/`Meta` is the literal Command key;
- `Plus` is the plus key: write `Ctrl+Plus`, not `Ctrl++`;
- punctuation is written as its symbol for readability: `Ctrl+,`, `Ctrl+.`, `Ctrl+/`;
- a Cyrillic letter is translated to a physical key with the Russian layout table: `Ctrl+В` → `Ctrl+D`, `Ctrl+А` → `Ctrl+F`, `Ctrl+М` → `Ctrl+V`.

### JSON import

```json
{
  "version": 2,
  "profile": "custom",
  "bindings": [
    {"action": "cmd.move", "keys": ["Ctrl+D", "Alt+M"]},
    {"action": "cmd.wall", "keys": ["W", "Ctrl+Alt+W"]}
  ]
}
```

JSON is an import format and the format of `settings.json`; it is no longer a separate export choice.

## Import and export

- **Import** supports `.txt`, `.bks` and `.json`. Markdown is reference documentation, not a backup: an `.md` file is refused for import.
- A preview shows how many bindings were read, errors with line numbers, and conflicts before anything is applied.
- Replace everything replaces the set; Add to the current set appends; conflicts are skipped and reported.
- Before replacing, `shortcuts.bak` is written beside the settings file.
- **Export** writes the text `.txt`/`.bks` format. A JSON export button is intentionally not offered.
- Limits: 256 KiB, 10,000 lines, 4,096 bindings.

## Markdown help

Help (Markdown)… in the Keyboard Shortcuts dialog writes `openarchistudio-shortcuts.md`:

- every action in the registry, including actions without keys;
- one table per category with exactly two columns: **Command** and **Active**;
- **Active** lists every combination that currently works, including combinations assigned by the user;
- a separate reference table of reserved and system combinations;
- hints in the interface language's layout, such as `Ctrl+Z (Ctrl+Y)` in German, `W (Z)` in French, `Ctrl+1 (Ctrl+Ă)` in Vietnamese, `Ctrl+D (Ctrl+В)` in Russian or `Ctrl+A (AltGr+Ą)` in Polish.

After saving, the dialog shows one clickable link to the file. The link opens the file with the application associated with `.md` in the operating system (for example MarkText), not in a browser.

The file can be opened in GitHub, VS Code, Obsidian, or printed. It cannot be imported; use `.bks`, `.txt`, or `.json` for a backup.

## Fixed keys in Modify

Space acts on the selection, in this order: walls, stairs, doors and windows in it flip; with none of them, one component or column, or a dragged selection, turns a quarter turn; otherwise the selected plan symbols' circuit labels step round (right, above, left, below). `Ctrl+Space` (`Cmd+Space` on macOS, where the system takes it for Spotlight unless that is turned off) always steps the labels of the selected symbols, even beside walls that Space flips. Each press is one Undo step. `Ctrl+Space` is not reserved: an action assigned to it in Keyboard Shortcuts runs instead.

## Reserved keys

These cannot be assigned: `Esc`, `Enter`, `Tab`, `Backspace`, `Space`, the arrow keys, and the system's clipboard chords `Ctrl+C`, `Ctrl+X` and `Ctrl+V` (`Cmd` on macOS). The dialog, an import and a hand-edited `settings.json` all refuse them. A digit alone can't be assigned either: it begins a typed length. A letter alone can, and it waits while a length is being typed.

These can be assigned with a warning: `Delete`, `F1`–`F12`, `Ctrl+Alt+…` (AltGr), `Ctrl+Shift+Esc`, `Alt+F4`, `Alt+Tab`, `Ctrl+Esc`; on macOS, `Cmd+Tab`, `Cmd+Space`, and other combinations intercepted by the system.

## settings.json

```json
{
  "shortcuts": {
    "version": 2,
    "profile": "archicad",
    "overrides": [
      {"action": "cmd.move", "keys": ["Ctrl+D", "Alt+M"]},
      {"action": "ui.view.guides", "keys": []}
    ],
    "active_preset": "Work keys",
    "presets": [
      {
        "name": "Work keys",
        "base": "archicad",
        "bindings": [
          {"action": "cmd.move", "keys": ["Ctrl+D", "Alt+M"]},
          {"action": "cmd.wall", "keys": ["W"]}
        ]
      }
    ]
  }
}
```

The file keeps the profile and what the user changed in it, each action with all its keys; an action with none is one the user
cleared, so an update does not bring its default back. A key the window can't read (letters in a row among them) is left out.

`presets` and `active_preset` are optional and are ignored by builds that do not know them, which still read `bindings` as before. A built-in set in `active_preset` is written as `builtin:<code>` (`builtin:archicad`); a user's preset is written by its name. Presets are application settings: exporting or importing a `.bks` file changes the current set only, never the preset list.

## How to see every combination

1. Manage > Shortcuts.
2. Help (Markdown)… to save the cheat sheet.
3. Or use the dialog table directly with the All filter and search.

`.md` is reference documentation; `.bks`, `.txt`, and `.json` are backups for import.
