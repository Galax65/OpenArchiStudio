"""Assemble the x64 Windows release after building bimcraft and bimcraft-cli."""

import os
import subprocess
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile


ROOT = Path(__file__).resolve().parents[2]


def main():
    revision = subprocess.check_output(
        ["git", "rev-parse", "--short=8", "HEAD"], cwd=ROOT, text=True
    ).strip()
    target = ROOT / os.environ.get("CARGO_TARGET_DIR", "target")
    name = f"OpenArchiStudio-{revision}-windows-x64"
    output = target / (name + ".zip")
    files = {
        Path(item): ROOT / item
        for item in ("LICENSE-MIT", "LICENSE-APACHE", "NOTICE", "README.md", "OpenArchiStudio.pyw")
    }
    for exe in ("OpenArchiStudio.exe", "bimcraft-cli.exe"):
        files[Path(exe)] = target / "release" / exe
    for family in ("ibm-plex-mono", "ibm-plex-sans", "inter"):
        license_file = Path("fonts") / family / "OFL.txt"
        files[license_file] = ROOT / "assets" / license_file
    reader = ROOT / "tools" / "pln-import"
    for path in [reader / "README.md", *sorted(reader.glob("*.py"))]:
        files[path.relative_to(ROOT)] = path
    for file in files.values():
        if not file.is_file():
            raise FileNotFoundError(file)
    with ZipFile(output, "w", compression=ZIP_DEFLATED, compresslevel=6) as archive:
        for relative, source in files.items():
            archive.write(source, Path(name) / relative)
        archive.writestr(
            f"{name}/START.txt",
            f"OpenArchiStudio · {revision} · Windows x64\n\n"
            "Распакуйте папку целиком и запустите OpenArchiStudio.exe.\n"
            "Для экспериментального импорта PLN запустите OpenArchiStudio.pyw "
            "через Python 3.10 или новее. Возможности импорта описаны в tools/pln-import/README.md.\n\n"
            "Выделите объект. Колесо над верхним табло прокручивает свойства по горизонтали. "
            "Кнопка справа от табло включает перенос полей на следующие строки.\n",
        )
    print(output)


if __name__ == "__main__":
    main()
