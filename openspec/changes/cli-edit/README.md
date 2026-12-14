# cli-edit

Wave 1. Depends on: none. New dots edit <target>: opens $VISUAL/$EDITOR; --json returns path/content/sha/language; --write --expect <sha> reads stdin, refuses with edit-conflict, writes only resolved paths, lints the file and returns diagnostics. Targets: package, pkg:file, bundle, override address (scaffolded), todo id, machine.
