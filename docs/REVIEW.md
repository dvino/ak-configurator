[Русский](ru/REVIEW.md)

# Desktop review · beta.6

Scope covers the single wired AK820 candidate, the Entropy 0.10.0 merge, desktop controls, MCP, packaging, bilingual guides and [verification limits](STATUS.md). The [earlier reviews](https://github.com/dvino/ak-configurator/blob/34a5a23331475da8822028d51b383a177ff21001/docs/REVIEW.md) apply to their original versions.

## Findings and follow-up checks

| Area | Finding | Correction and check |
| --- | --- | --- |
| USB ownership | A partial scan could dispose of a current connection or start a second background probe. A timeout could lead to another automatic attempt. | Keep the current instance on a partial scan, retire missing USB paths, exclude the AK820 from the generic host bridge and require an explicit reread after failure. Hotplug, stale-session and failed-read tests pass. |
| Lock and update | A failed command could leave the old unlocked state visible. An update needs a fresh hold on the same device even if it is already unlocked. | Clear a failed state, check the exact key coordinates and count only device samples. Tests cover a key released early, cancellation at the loader boundary, changed data after the hold and interrupted transfers. |
| Vial | IDs 22 and 23 have different meanings in classic Vial. The read-only filter also blocked the AK820 requests. | Keep eight IDs in the standard query. Use FD 0A for Caps Word language and Leader timeout. Verify ID echoes, value limits and trailing bytes. Replay all three vectors and reject wrong prefixes. |
| Combo interval | Review found a four-digit input limit in the Combo editor. Entering 10,000 ms there gave 1,000 ms. | Use the five digits needed by the AK820 project. A regression test edits the field by typing and pasting, checks 0 and 10,000 ms in both views and undoes all three edits. |
| Settings | Backup validation must precede any use of defaults. No older record may enter the single current model. | Compare the exact image and version 3 record first. The private model checks the reference packer and corrupted settings. The public executable has no approved install pair. |
| Lighting | Changing an effect during indicator refresh could drop the action. Continuous Direct frames could suspend language changes indefinitely. | Wait for the same healthy session, keep the last pending choice and allow indicator refresh between complete frames. Fault injection stops both paths. |
| MCP settings | The modeled write path used the standard Vial command for the two AK820-specific settings. | Share command formatting with restore and check both namespaces in a simulated session. Production still refuses saved writes before any I/O. A locked model also refuses them. |
| MCP | Missing optional preferences could block the current settings file. Ambiguous argument names could be misread or leave the caller waiting. | Apply desktop defaults and preserve unknown fields. Reject duplicate keys before routing. Tests check a recoverable invalid request, the next valid call and persistence across two processes. |
| Linux helper | The desktop portal kept a subscription and UI state for each reopened window. The inherited console exporter also occupied Entropy's private socket. | Tie theme observation to the editor lifetime. Keep the Entropy exporter in tests only. Reject both forms of `--export-layout` before opening a file or device. A private desktop session showed one theme listener with the window open and none after leaving it. The editor reopened in the same process, with no export socket. |
| Tray and Linux USB setup | The tray used fixed English labels. A denied USB request left the welcome screen unchanged. | Menu labels follow the selected language. Setup now checks the result and the installed rule. A failure appears on the welcome screen and in the settings row. The demo has no setup button. |
| Windows MCP client | Both Windows jobs decoded the UTF-8 symbol in `⏯ Play` as Windows-1252 and stopped while reading the first page of keys. | Set UTF-8 for all MCP test pipes. Check the actual knob legend. Verified in Linux subprocess tests simulating Windows-1252, Windows-1251 and ASCII defaults. |
| Windows | The [first run](https://github.com/dvino/ak-configurator/actions/runs/52034560764) failed to match a Super combination and replace open notification history on both x86_64 and ARM64. | Search accepts four names with either separator. Local preferences and history now use a same-directory rename. Tests cover old and new readers and cleanup on failure. Wine 10 returned access denied with an open reader. Native Windows results are tracked separately. |
| Application update | The download hint implied a portable archive could update any installation. | Independent review identified missing Windows installer verification steps. The app and MCP now prompt for a separate checksum check. Both guides cover portable copies and setup. Tests check the guide names and Windows hint. |
| Documentation | Some inherited guides still sent users to Entropy downloads and backup instructions. | Both languages now point to the AK Configurator manuals. Original instructions are linked separately at the Entropy revision. The memory check uses the correct executable name. |
| CPU session | The settings test used synthetic replies outside the settings page. | A separate [session check](../BUILD.md#check-a-complete-session-on-the-cpu-model) now compares every packet after image verification and checks restored colors in simulated RAM. A local fault test rejected 13 altered traces, including false confirmation at 2,999 ms. |

Independent source reviews covered device identity, backup and restore, connection ownership, lighting, unlock, update and MCP. The checks above include later integration fixes. No reviewer used a physical keyboard.

## Integrated review

Separate reviews of the integrated source, guides and evidence covered device policy, desktop behavior, MCP and packaging. The guide conflict above came from packaging review. Approval of a device operation and qualification on a physical keyboard are outside this review.

The final review of [81c104e4](https://github.com/dvino/ak-configurator/commit/81c104e48c4edd4d2f345b9007289d42f10e84cf) distinguished 11 returns to the helper from the final Quit. A repeat run recorded exit code 0 after the twelfth open. One packaging run compared documents while an edit was in progress. All 76 tests passed on an unchanged source tree.
