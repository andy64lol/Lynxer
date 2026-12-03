# npm distribution (skeleton)

Publishes the Wynxer CLI as `@andy64lol/wynxer`. This is a binary wrapper:
`postinstall` downloads the matching platform release asset from GitHub and
places it in `bin/`, then the `wynxer` bin entry invokes it.

Files:

| File | Purpose |
|------|---------|
| `package.json` | Package metadata and the `wynxer` bin entry |
| `scripts/install.js` | Downloads the release binary for `process.platform`/`process.arch` |
| `bin/` | Where the downloaded binary is staged (gitignored) |

Publishing is optional and tracked as such in `wynxer/todo.md`. To publish:

```sh
cd packaging/npm
npm version 0.1.0
npm publish --access public
```

No publish has been attempted; this is scaffolding only.
