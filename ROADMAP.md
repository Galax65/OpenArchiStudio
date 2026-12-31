# OpenArchiStudio roadmap

The goal is to take an architectural project from the first plan to a legible, repeatable drawing set. For implemented features and known limits, see [current capabilities](docs/status.md). The priorities below carry no release dates or version promises.

## Drafting and navigation

- Make placement and editing consistent across plans, sections, elevations and 3D. Keep dimensions, snapping, the information box and object properties predictable when the selection changes.
- Keep large models responsive while opening, navigating and undoing edits. Compare the same [public workload](docs/performance.md) before and after each change. Record frame time, peak memory and output size.

## Documentation

- Improve sheet composition, drawing refresh and PDF output. Check line weights, fonts, dimensions, annotations and schedules on the printed page.
- Extend [public examples](samples/README.md) to demonstrate multi-sheet drawings, drawing updates and common coordination tasks. A contributor should be able to reproduce an issue without a customer project.

## Objects and interoperability

- Grow the original starter library. Keep variants and per-instance overrides editable across the desktop and command line. See the [object and library plan](docs/object-library-plan.ru.md).
- Extend [read-only PLN and PLA import](crates/archicad/README.md) and report unsupported data precisely. Compare geometry, drawings and quantities separately. Keep imported libraries separate from built-in content.
- Improve IFC exchange, DWG and DXF drawing fidelity, linked models, survey coordinates and site workflows.

## Automation and collaboration

- Keep the desktop, command line and MCP on one engine. Improve [command schemas and error reporting](docs/rfc-mcp-command-schemas-and-errors.md).
- Exercise recovery, undo, conflicting edits and reconnection in [live sessions](docs/areas/cowork.md) and [shared folders](docs/worksharing-agents.md).

## Before a stable release

Test representative projects on each supported platform. Review installation, recovery and file compatibility. Verify the release source, third-party notices and distribution settings for each package. Keep release claims tied to reproducible results.
