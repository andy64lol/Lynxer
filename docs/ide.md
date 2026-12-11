# IDEs

The IDEs are now separate binaries in the [Bobcat](bobcat.md) project. Lynxer
and Wynxer keep convenience launchers so the old commands still work.

## From Lynxer

| Command | Launches |
|---------|----------|
| `lynxer --gui-ide` | `bobcat --gui --lynxer <absolute path to this interpreter>` |
| `lynxer --cli-ide [file.lynx]` | `bobcat --cli [file.lynx]` |

`--gui-ide` takes no arguments; `--cli-ide` takes at most one file. Both refuse
to guess: if no Bobcat binary is found they print where they looked.

## From Wynxer

| Command | Launches |
|---------|----------|
| `wynxer --gui-ide` | `bobcat --gui --wynxer <absolute path to this compiler>` |
| `wynxer --cli-ide [file]` | `bobcat --cli --wynxer <absolute path> [file]` |

Running the terminal IDE from a Wynxer project directory (`.wynxcfg` plus a
`.wpf` page) automatically enters Bobcat's specialised Wynxer mode.

## Binary resolution

Both launchers accept an explicit override:

| Variable | Meaning |
|----------|---------|
| `BOBCAT_IDE` | Path to a Bobcat binary (or a directory containing it) |
| `WYNXER_IDE` | Same, for Wynxer's launcher |
| `LYNXER_IDE` | Legacy override, still honoured by Lynxer |

Otherwise they look beside the running executable, under
`<prefix>/lib/lynxer`, in `bobcat/target/{release,debug}` relative to the
repository, and finally in `PATH`. Build the IDEs with `make buildBobcat` from
the repo root; installing the `bobcat` package is enough for an installed
`lynxer` to find it.

## Key bindings

See [bobcat-cli.md](bobcat-cli.md) and [bobcat-ide.md](bobcat-ide.md).
