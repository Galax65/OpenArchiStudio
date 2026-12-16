"""Start a portable or development build with its adjacent PLN converter."""

import os
import subprocess
import sys
from pathlib import Path


def main():
    root = Path(__file__).resolve().parent
    binaries = root if (root / "OpenArchiStudio.exe").is_file() else root / "target" / "debug"
    app = binaries / "OpenArchiStudio.exe"
    cli = binaries / "bimcraft-cli.exe"
    reader = root / "tools" / "pln-import" / "convert.py"
    python = Path(sys.executable).with_name("python.exe")
    for path in (app, cli, reader, python):
        if not path.is_file():
            raise FileNotFoundError(f"{path}\n\ncargo build --locked -p bimcraft -p bimcraft-cli")
    env = dict(
        os.environ,
        BIMCRAFT_PLN_PYTHON=str(python),
        BIMCRAFT_PLN_READER=str(reader),
        BIMCRAFT_PLN_CLI=str(cli),
    )
    subprocess.Popen([str(app), *sys.argv[1:]], env=env, creationflags=subprocess.CREATE_NO_WINDOW)


if __name__ == "__main__":
    try:
        main()
    except OSError as error:
        if sys.stderr is not None:
            raise
        from tkinter import messagebox

        messagebox.showerror("OpenArchiStudio", str(error))
        sys.exit(1)
