# Fonts

The SecondBrain theme uses **Timeless Grotesk** (weights 400, 500, 600) for all text.
The files are not checked in: Timeless delivers them by email from https://timeless.co/type.

Put the `.otf` or `.ttf` files in this folder, keeping their license file next to them.
Dev builds load them from here and `scripts/bundle.sh` copies them into the app bundle.
Without them the app uses the system sans-serif font.
