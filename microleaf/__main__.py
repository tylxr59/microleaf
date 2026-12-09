import sys

if len(sys.argv) > 1 and sys.argv[1] == "gui":
    del sys.argv[1]
    from .gui.app import main
else:
    from .cli import main

main()
