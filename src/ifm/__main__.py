"""Allow ``python -m ifm`` to run the CLI."""

from __future__ import annotations

from ifm.cli.main import main

if __name__ == "__main__":
    raise SystemExit(main())
