# Local Home widgets

[Русский](WIDGETS.md) · [SDK](../src/widgetSdk.mjs) · [JSON validator](../scripts/validate-widget.mjs)

For the current track and lyrics outside Luma, see [Smooth and Windows](WHATS-NEW-331.en.md#smooth-and-windows) and [OBS and widget files](WHATS-NEW-330.en.md#files-for-widgets).

A widget is a local card with a title, a short message and up to two navigation buttons. The player renders it and handles button presses. You can write a card in a text editor, then check it without opening the player or signing in.

## Example gallery

| Example | Use case | Buttons |
| --- | --- | --- |
| [Organize your albums](../examples/organize-albums.json) | Check a new folder and browse your albums | My files, Library |
| [Слушать дальше](../examples/recent-to-queue.json) | Find a track you played yesterday and review what comes next | History, Queue |
| [Вечерняя подборка](../examples/widget.json) | Pick an existing playlist or build a queue from local files | Playlists, My files |

The title and message stay in the author's language. Button labels follow the player language. You can add all three examples to an empty profile.

## Install a widget

1. Save a sample JSON file as UTF-8 without a byte order mark.
2. Open **Settings → Interface → Local widgets → Choose JSON file**.
3. Review the ID, text and destination buttons. Select **Allow and add** to install it in the current profile. Cancel or press Esc to close the preview without saving.
4. Open Home and try both buttons. A card can navigate only when you click a button.

Each profile supports four cards, including disabled ones. A switch hides or shows a card. Removal requires confirmation and leaves the original file in place. To update a widget, remove the existing card before adding the new file with the same ID.

## API 1

Each file contains one JSON object with exactly six required fields. The file size limit is 100,000 bytes.

| Key | Accepted value |
| --- | --- |
| `type` | The string `noctlume.widget` |
| `version` | The number `1` |
| `id` | A unique ID of 3–40 characters. Start with a lowercase ASCII letter, then use lowercase ASCII letters, digits or hyphens |
| `title` | Up to 48 Unicode code points |
| `text` | Up to 160 Unicode code points |
| `actions` | An array of zero, one or two distinct action IDs |

Both title and text must contain at least one letter or number. Use Unicode NFKC, letters, combining marks, numbers, ordinary spaces and punctuation from `.,!?«»()'—–-`. A period must be followed by a space or the end of the string. Avoid leading or trailing spaces, newlines, invisible controls, addresses and markup.

| Action | Destination |
| --- | --- |
| `files` | My files |
| `library` | Library |
| `lists` | Playlists. Opens **Library → Playlists** |
| `history` | History |
| `queue` | Queue |

The card cannot read screen contents, profile information, files or listening history. It cannot run code, use the network or open links. The player retains its usual capabilities once the user enters a section.

## Create a card

Edit one of the JSON examples or use [the SDK](../src/widgetSdk.mjs) inside your own generator. Distribute only the resulting JSON file.

```js
import { defineWidget, validateWidget } from './src/widgetSdk.mjs'

const card = defineWidget({
  id: 'my-queue',
  title: 'After work',
  text: 'Review the next few tracks before heading out.',
  actions: ['queue'],
})
const json = JSON.stringify(card, null, 2)
validateWidget(JSON.parse(json))
```

`defineWidget` supplies the type, version and an empty actions array by default. `validateWidget` checks a parsed object and returns a clean copy or throws a `WidgetError` with `code` and `message`. `widgetActions` lists the supported keys and original button labels. To simulate an installation, call `addWidget(records, card)` with an array of `{ widget, enabled }` records. It returns a new array and leaves the original untouched.

## Validate before sharing

Run these commands from the repository root with Node.js 24. The CLI uses the player's own validation and installation rules. No npm dependencies are required for these checks.

```sh
node scripts/validate-widget.mjs --en examples/organize-albums.json
node scripts/validate-widget.mjs --en --profile examples/widget.json examples/recent-to-queue.json
node scripts/validate-widget.mjs --en --json --examples --profile
node scripts/check-widgets190.mjs
node --test scripts/check-widget-cli.mjs
```

| Mode | Behavior |
| --- | --- |
| One or more paths | Validate 1–64 local JSON files independently. Quote paths containing spaces. Use `--` before names beginning with a hyphen |
| `--profile` | Simulate adding accepted cards to one empty profile in memory. Reject duplicate IDs and a fifth card. A rejected file does not use a slot |
| `--examples` | Check the bundled gallery instead of listing paths |
| `--json` | Print one JSON report to stdout for automation |
| `--en` | Use English diagnostics and button labels |

The command reads the input files without modifying them, installing cards or opening your real profile. A zero exit code means success. Exit code 1 means at least one rejected file. Exit code 2 means invalid command usage.

For a validation run, the JSON report includes the overall `ok` result, the `profile` flag and an ordered `results` array. Files have a one-based `index` and individual `ok` result. Success includes `id`, `version`, `bytes`, `titleLength`, `textLength` and `actions`. Failures include `code` and `message`. The output omits paths, titles and body text.

| Code | What to check |
| --- | --- |
| `file`, `extension`, `size` | Read access, a JSON extension and the 100,000-byte limit |
| `encoding`, `json` | UTF-8 without BOM and valid JSON syntax |
| `schema`, `id`, `title`, `text`, `actions` | API 1 fields and their constraints |
| `duplicate`, `capacity` | A repeated ID or a full simulated profile |
| `usage` | Run with `--help` to see valid options |

## Contribute and test

For a new sample, add the JSON file under `examples/`, update the gallery here and in [the Russian guide](WIDGETS.md), then update the bundled list in `scripts/validate-widget.mjs` and its [CLI test](../scripts/check-widget-cli.mjs). In the change description, explain the use case and where each button leads.

After building the UI with Vite, run `node scripts/check-home-web130.mjs` with Chrome and playwright-core installed. This test substitutes the system file picker and uses a synthetic profile.

The player stores validated copies in `settings.homeWidgets` for the current profile. It checks them again when reading saved data. You may move the original file after installation. Settings and Home layout exports exclude widgets. Full profile backups can include widget text. Keep credentials and personal information out of your cards.
