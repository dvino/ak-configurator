[Русский](ru/PLAN.md)

# Maintenance

The published 0.1.0 desktop release targets firmware 0.6.0 (the exact beta.7 Main image). For the unpublished 0.2.0-beta.1, the approved editor target is the exact wired 0.7.0-beta.1 Main image. Keep the six-platform build and packaging checks and prioritize reproducible user-reported issues.

See [requirements](REQUIREMENTS.md), [compatibility](STATUS.md) and [build instructions](../BUILD.md). [Earlier development plans](https://github.com/dvino/ak-configurator/blob/v0.1.0-beta.3/docs/PLAN.md) remain available.

## Current work

- Prepare the unpublished 0.2.0-beta.1 for firmware 0.7.0-beta.1. Verify the new Vial actions, exact image, update rules and six desktop packages. Check compatibility with firmware 0.6.0 and Windows startup before publication. Upgrading from 0.6.0 to 0.7.0-beta.1 requires a settings reset. Verify the warning before installation and block transfer even when the schema matches.
- Check manual Windows upgrades from Setup and ZIP, portable mode, same-folder conversion and preservation of personal files. Review user workflows across the app before publication.
- Check automatic handoff from standalone MCP on hardware. Linux models cover both startup orders, edit conflicts, editing between lighting frames and recovery after a dropped connection. Windows and macOS still need runtime checks.
- On `desktop-dev` the editor and MCP share one keyboard connection. The server reads saved annotations, caches search results for pagination and verifies firmware on a fresh connection. The editor coalesces connection progress messages. Scan and connection workers request a repaint when results are ready. Test ownership transfer in both directions and input language indicator recovery on hardware.
- In `desktop-dev`, the build prepares launch images. While the graphics driver renders the splash screen, a worker loads preferences. Closing the window waits for any settings migration to finish. Startup skips extra rules when text expansion is off. During animation, the editor checks for a second launch at most ten times per second. MCP reuses tool schemas and looks up exact codes without building the full catalog. Before release, measure cold starts on Windows and test the in-app installer handoff on x86_64 and ARM64, including cancellation, locked files and retry.
