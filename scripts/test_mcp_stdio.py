#!/usr/bin/env python3
"""Bounded subprocess contract checks for the development MCP mock only.

No physical device discovery is requested. PASS establishes stdio/mock host
behavior, not hardware, full P0 qualification, or independent SDK-client interop.
"""
import argparse
from collections import deque
import json
from pathlib import Path
import queue
import subprocess
import threading
import time

VERSIONS = ("2025-11-25", "2026-07-28")
TOOLS = {"ak820_devices", "ak820_session", "ak820_project", "ak820_annotations", "ak820_keycodes", "ak820_preferences", "ak820_startup", "ak820_application", "ak820_lighting", "ak820_keyboard", "ak820_backup", "ak820_restore", "ak820_reset", "ak820_update", "ak820_help", "ak820_read", "ak820_tests", "ak820_trace", "ak820_operation"}


class Client:
    def __init__(self, binary, version, backend="mock", access="read-only", expose=False):
        flags = ["--mcp-stdio"] if backend is None else ["--mcp-stdio", f"--mcp-access={access}", f"--mcp-backend={backend}"]
        if expose:
            flags.append("--mcp-expose-bindings")
        self.expose = expose
        # MCP stdio always uses UTF-8, including on Windows with a legacy code page.
        self.process = subprocess.Popen(
            [str(binary), *flags],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
            text=True, encoding="utf-8", bufsize=1)
        self.lines = queue.Queue()
        self.stderr = deque(maxlen=64)
        self.closed = False
        self.next_id = 0
        self.version = version
        self.backend = "mock" if backend == "mock" else "hid"
        self.modern = version == "2026-07-28"
        self.reader = threading.Thread(target=self._read, daemon=True)
        self.err_reader = threading.Thread(target=self._read_stderr, daemon=True)
        self.reader.start()
        self.err_reader.start()
        try:
            if self.modern:
                # rmcp 3.8 implements SEP-2575 discovery/per-request metadata:
                # modern protocol has no initialize/initialized lifecycle.
                discovered = self.request("server/discover", {})
                assert version in discovered.get("supportedVersions", []), (
                    f"Modern discovery does not advertise {version}: {discovered}")
                assert discovered.get("resultType") == "complete", discovered
                assert "ttlMs" in discovered and "cacheScope" in discovered, discovered
                assert discovered["capabilities"].get("tools") is not None, discovered
            else:
                initialized = self.request("initialize", {"protocolVersion": version,
                    "capabilities": {}, "clientInfo": {"name": "ak820-stdio-contract", "version": "1"}})
                if initialized.get("protocolVersion") != version:
                    raise AssertionError(f"Protocol-version mismatch: requested {version}, got {initialized.get('protocolVersion')}")
                self.notify("notifications/initialized")
        except BaseException:
            self.close(require_success=False)
            raise

    def _read(self):
        try:
            for line in self.process.stdout:
                self.lines.put(line)
        finally:
            self.lines.put(None)

    def _read_stderr(self):
        for line in self.process.stderr:
            self.stderr.append(line[-1024:])

    def raw(self, text):
        self.process.stdin.write(text)
        self.process.stdin.flush()

    def notify(self, method, params=None):
        self.raw(json.dumps({"jsonrpc": "2.0", "method": method, "params": params or {}}) + "\n")

    @staticmethod
    def decode(line):
        try:
            message = json.loads(line)
        except (ValueError, TypeError) as exc:
            raise AssertionError(f"Non-protocol stdout: {str(line)[:200]!r}") from exc
        if not isinstance(message, dict) or message.get("jsonrpc") != "2.0":
            raise AssertionError(f"Non-JSON-RPC stdout: {message!r}")
        return message

    def request(self, method, params, reject_unrelated=False):
        self.next_id += 1
        ident = self.next_id
        if self.modern:
            params = dict(params)
            params["_meta"] = {
                "io.modelcontextprotocol/protocolVersion": self.version,
                "io.modelcontextprotocol/clientInfo": {"name": "ak820-stdio-contract", "version": "1"},
                "io.modelcontextprotocol/clientCapabilities": {},
            }
        self.raw(json.dumps({"jsonrpc": "2.0", "id": ident, "method": method, "params": params}) + "\n")
        deadline = time.monotonic() + 10
        while True:
            try:
                line = self.lines.get(timeout=max(0.001, deadline - time.monotonic()))
            except queue.Empty as exc:
                raise AssertionError(f"Timed out waiting for {method}") from exc
            if line is None:
                raise AssertionError(f"Server closed while awaiting {method}: {''.join(self.stderr)[-4096:]}")
            message = self.decode(line)
            if reject_unrelated and message.get("id") != ident:
                raise AssertionError(f"Unexpected response to discarded frame: {message}")
            if message.get("id") == ident:
                if "error" in message:
                    raise AssertionError(f"{method} JSON-RPC error: {message['error']}")
                result = message["result"]
                if self.modern:
                    assert result.get("resultType") == "complete", f"Missing modern result discriminator for {method}: {result}"
                else:
                    assert "resultType" not in result, f"Modern result leaked into legacy {method}: {result}"
                return result
            if time.monotonic() >= deadline:
                raise AssertionError(f"Timed out waiting for {method} amid unrelated messages")

    def request_error(self, method, params):
        self.next_id += 1
        ident = self.next_id
        if self.modern:
            params = dict(params, _meta={
                "io.modelcontextprotocol/protocolVersion": self.version,
                "io.modelcontextprotocol/clientInfo": {"name": "ak820-stdio-contract", "version": "1"},
                "io.modelcontextprotocol/clientCapabilities": {},
            })
        self.raw(json.dumps({"jsonrpc": "2.0", "id": ident, "method": method, "params": params}) + "\n")
        deadline = time.monotonic() + 10
        while time.monotonic() < deadline:
            try:
                line = self.lines.get(timeout=max(0.001, deadline - time.monotonic()))
            except queue.Empty as exc:
                raise AssertionError(f"Timed out waiting for error from {method}") from exc
            assert line is not None, f"Server closed awaiting {method}"
            message = self.decode(line)
            if message.get("id") == ident:
                assert "error" in message, message
                return message["error"]
        raise AssertionError(f"Timed out waiting for error from {method}")

    def tool(self, name, arguments, error=None):
        result = self.request("tools/call", {"name": name, "arguments": arguments})
        value = result.get("structuredContent")
        assert isinstance(value, dict), f"Missing structuredContent: {result}"
        texts = [json.loads(item["text"]) for item in result.get("content", []) if item.get("type") == "text"]
        assert value in texts, "Text fallback disagrees with structuredContent"
        assert value.get("format") == "ak820-mcp-result-1"
        assert value.get("backend") == self.backend
        if name == "ak820_application" and arguments["action"] in ("about", "report") and not error:
            assert value.get("evidence") == "local_application"
        elif name == "ak820_help" and not error:
            assert value.get("evidence") == "local_help"
        elif name == "ak820_keycodes" and not error:
            assert value.get("evidence") == "local_catalog"
        elif self.backend == "mock" and name != "ak820_keycodes":
            assert value.get("evidence") == "host_model"
        assert value["verification"]["setters_sent"] == 0
        assert value["verification"]["physical_behavior_validated"] is False
        if error:
            assert result.get("isError") is True, result
            assert value.get("error", {}).get("code") == error, value
        else:
            assert not result.get("isError") and value.get("error") is None, value
        return value

    def resource(self, uri):
        result = self.request("resources/read", {"uri": uri})
        contents = result.get("contents", [])
        assert contents, result
        return json.loads(contents[0]["text"])

    def close(self, require_success=True):
        if self.closed:
            return
        self.closed = True
        try:
            self.process.stdin.close()
        except (BrokenPipeError, OSError):
            pass
        try:
            code = self.process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            self.process.kill()
            self.process.wait(timeout=5)
            raise AssertionError("Server did not exit within five seconds after EOF")
        finally:
            self.reader.join(timeout=1)
            self.err_reader.join(timeout=1)
        while not self.lines.empty():
            line = self.lines.get_nowait()
            if line is not None:
                self.decode(line)
        if require_success:
            assert code == 0, f"Server exited {code} after EOF: {''.join(self.stderr)[-4096:]}"


# Denial must happen before parsing even malformed arguments and without touching HID.
FORBIDDEN = ("ak820_backup_raw", "ak820_prepare", "ak820_restore_raw", "ak820_execute",
             "ak820_export", "ak820_hid", "ak820_nonexistent")

def assert_denials(client):
    for name in FORBIDDEN:
        for arguments in ({}, {"action": ["invalid"], "path": "/forbidden", "unexpected": True}):
            client.tool(name, arguments, "authorization_denied")

def assert_catalog(catalog):
    assert catalog["release"] == "v0.7.0-beta.1", catalog
    assert catalog["status"] == "beta" and catalog["profile"] == "main", catalog
    assert catalog["release_approved"] and catalog["flashing_authorized"]
    assert catalog["authorization_scope"] == "published_target"
    assert catalog["desktop_vial"] == {
        "requires_exact_session": True, "settings": True, "backup": True,
        "restore": True, "factory_reset": True, "restore_and_reset_require_hold": True}
    assert catalog["update_requires_check"] and catalog["update_requires_physical_confirmation"]
    from test_mcp_editors import BOARD, VIAL
    assert catalog["settings_record_version"] == 4
    assert catalog["limits"]["macro_bytes"] == 4096
    assert catalog["limits"]["combo_keys"] == 4
    assert catalog["limits"]["alt_repeat_keys"] == 8
    assert len(catalog["settings"]) == 30
    assert catalog["runtime_qmk_settings_ids"] == list(VIAL)
    assert catalog["runtime_ak820_settings_ids"] == list(BOARD)
    for namespace, expected in (("ak820", BOARD), ("vial", VIAL)):
        settings = {s["qsid"]: s for s in catalog["settings"] if s["namespace"] == namespace}
        assert {k: (s["min"], s["max"], s["default"]) for k, s in settings.items()} == expected
    settings = {s["qsid"]: s for s in catalog["settings"] if s["namespace"] == "vial"}
    assert settings[21]["wire_width_bytes"] == 4
    assert sum(settings[21]["bits"].values()) == 1023
    assert settings[3]["bits"] == {"enabled": 1, "allow_modifiers": 2, "exclude_letters": 16,
                                    "exclude_numbers": 8, "exclude_special_keys": 4, "repeat": 32,
                                    "no_auto_repeat": 64}
    settings = {s["qsid"]: s for s in catalog["settings"] if s["namespace"] == "ak820"}
    assert settings[24]["choices"] == {f"layer_{i}": 1 << i for i in range(6)}
    assert settings[22]["choices"] == {"en": 0, "ru": 1}
    assert settings[23]["min"] == 1 and settings[23]["max"] == 1000 and settings[23]["unit"] == "ms"
    assert catalog["led_mapping"] == "ak820-beta7-slot-map-v1"
    modules = catalog["modules"]
    assert len(modules) == 17 and len(set(modules)) == 17
    assert all(isinstance(module, str) and module for module in modules)
    for field in ("hardware_validated", "settings_writes_authorized",
                  "backup_authorized", "restore_authorized"):
        assert catalog[field] is False, catalog


def exercise(binary, version):
    client = Client(binary, version)
    try:
        tools = client.request("tools/list", {})["tools"]
        assert {tool["name"] for tool in tools} == TOOLS
        annotations = {tool["name"]: tool["annotations"] for tool in tools}
        for name in ("ak820_keyboard", "ak820_backup", "ak820_restore", "ak820_reset", "ak820_update"):
            assert annotations[name]["destructiveHint"] and not annotations[name]["readOnlyHint"]
        for query in ("KC_VOLU", "Volume Up", "громкость выше", "0xa9"):
            result = client.tool("ak820_keycodes", {"target": "encoder", "query": query})
            assert result["data"]["entries"][0]["keycode"] == 0xa9
        assert client.tool("ak820_keycodes", {"query": "Fn"})["data"]["entries"][0]["keycode"] == 0x5221
        assert client.tool("ak820_keycodes", {"query": "AS_OFF"})["data"]["entries"][0]["keycode"] == 0x7c14
        for query, code in [
            ("KC_CPNL", 0xbf), ("KC_ASSISTANT", 0xc0),
            ("KC_MCTL", 0xc1), ("KC_LPAD", 0xc2), ("панель управления", 0xbf),
            ("KC_EXSEL", 0xa4), ("TL_LOWR", 0x7c77), ("TL_UPPR", 0x7c78),
            ("RGB_MATRIX_CYCLE_LEFT_RIGHT", 0x782d), ("QK_LEADER", 0x7c58),
        ]:
            hit = client.tool("ak820_keycodes", {"query": query})["data"]["entries"][0]
            assert hit["keycode"] == code and hit["description_ru"], (query, hit)
        for query, code in [("KC_MEH", 0x0700), ("KC_HYPR", 0x0f00)]:
            hit = client.tool("ak820_keycodes", {"target": "override_replacement", "query": query})
            assert hit["data"]["entries"][0]["keycode"] == code
            assert not client.tool("ak820_keycodes", {"target": "override_trigger", "query": query})["data"]["entries"]
        assert client.tool("ak820_keycodes", {"target": "combo_input", "query": "KC_VOLU"})["data"]["entries"][0]["keycode"] == 0xa9
        assert not client.tool("ak820_keycodes", {"target": "combo_input", "keycode": 0x01cd})["data"]["entries"]
        for code in range(0x5700, 0x5708):
            result = client.tool("ak820_keycodes", {"target": "encoder", "keycode": code})
            assert [e["keycode"] for e in result["data"]["entries"]] == [code]
            assert not client.tool("ak820_keycodes", {"target": "macro_tap", "keycode": code})["data"]["entries"]
        for target in ("combo_output", "tap_dance"):
            for code in (*range(0xcd, 0xe0), 0x01cd, 0x01df, 0x7c13, 0x7c5b, 0x7c7b):
                result = client.tool("ak820_keycodes", {"target": target, "keycode": code})
                assert [e["keycode"] for e in result["data"]["entries"]] == [code]
            for code in (0x10cd, 0x10df):
                assert not client.tool("ak820_keycodes", {"target": target, "keycode": code})["data"]["entries"]
        assert not client.tool("ak820_keycodes", {"keycode": 0x7c00})["data"]["entries"]
        client.tool("ak820_keycodes", {"limit": 49}, "INVALID_ARGUMENT")
        client.tool("ak820_keycodes", {"raw": True}, "INVALID_ARGUMENT")
        assert all(tool.get("inputSchema") and tool.get("outputSchema") for tool in tools)
        resources = client.request("resources/list", {})["resources"]
        assert {"ak820://server", "ak820://inputs", "ak820://catalog"}.issubset({r["uri"] for r in resources})
        assert client.resource("ak820://server")["access"] == "read-only"
        client.tool("ak820_backup", {"action": "list"}, "authorization_denied")
        client.tool("ak820_backup", {"action": "delete", "backup_id": "a" * 64,
                                     "confirm_delete": True}, "authorization_denied")
        assert client.resource("ak820://inputs")["inputs"] == []
        assert_catalog(client.resource("ak820://catalog"))
        # rmcp 3.8's bounded transport discards malformed/oversize lines and
        # continues. Verify recovery, not an invented JSON-RPC parse-error reply.
        client.raw('{"unterminated":\n')
        assert len(client.request("tools/list", {})["tools"]) == len(TOOLS)
        client.raw('{"jsonrpc":"2.0","id":-101,"id":-102,"method":"tools/list"}\n')
        client.raw('{"jsonrpc":"2.0","id":-103,"method":"tools/call",'
                   '"params":{"name":"ak820_devices","arguments":{"refresh":false,"refresh":true}}}\n')
        client.raw('{"jsonrpc":"2.0","id":-104,"method":"tools/call",'
                   '"params":{"name":"ak820_devices","arguments":{"refresh":false,"\\u0072efresh":true}}}\n')
        # Do not echo ambiguous IDs, notifications or the contents of rejected calls.
        # A valid request ID still gets a response if its arguments are ambiguous.
        for ident in (-103, -104):
            reply = client.decode(client.lines.get(timeout=5))
            assert reply == {"jsonrpc": "2.0", "id": ident, "error": {
                "code": -32600, "message": "Invalid request"}}, reply
        assert len(client.request("tools/list", {}, reject_unrelated=True)["tools"]) == len(TOOLS)
        client.raw("x" * 65537 + "\n")
        assert len(client.request("tools/list", {})["tools"]) == len(TOOLS)
        assert client.request_error("unknown/method", {})["code"] == -32601
        client.notify("notifications/cancelled", {"requestId": 999999, "reason": "contract test"})
        assert len(client.request("tools/list", {})["tools"]) == len(TOOLS)
        assert_denials(client)
        client.tool("ak820_devices", {"refresh": "yes"}, "INVALID_ARGUMENT")
        client.tool("ak820_devices", {"refresh": False, "raw_path": "/forbidden"}, "INVALID_ARGUMENT")
        inventory = client.tool("ak820_devices", {"refresh": True})
        assert [d["device_id"] for d in inventory["data"]["devices"]] == ["mock-1"]
        opened = client.tool("ak820_session", {"action": "open", "device_id": "mock-1", "load": "diagnostics"})
        assert opened["status"] == "accepted"
        operation = opened["data"]["operation_id"]
        deadline = time.monotonic() + 5
        while True:
            state = client.tool("ak820_operation", {"action": "status", "operation_id": operation})["data"]
            if state["state"] != "running":
                assert state["state"] == "completed", state
                opened = state["result"]
                break
            assert time.monotonic() < deadline, "Open operation deadline exceeded"
            time.sleep(0.01)
        session = opened["device_session_id"]
        assert client.tool("ak820_session", {"action": "status", "device_session_id": session})["data"]["state"] == "diagnostic"
        assert client.tool("ak820_read", {"device_session_id": session, "section": "identity"})["image"]["status"] == "synthetic"
        suites = client.tool("ak820_tests", {"action": "list"})["data"]["suites"]
        assert {s["suite_id"] for s in suites} == {"protocol.smoke", "protocol.errors"}
        errors = client.tool("ak820_tests", {"action": "run", "suite_id": "protocol.errors"})["data"]
        assert errors["synthetic"] is True and len(errors["checks"]) >= 10
        assert all(c["status"] == "PASS" for c in errors["checks"])
        smoke = client.tool("ak820_tests", {"action": "run", "suite_id": "protocol.smoke", "device_session_id": session})["data"]
        assert smoke["full_acceptance"] is False
        assert any(c["status"] == "SKIP" for c in smoke["checks"])
        report = client.resource("ak820://report/" + smoke["report_id"])
        assert report["data"]["suite_id"] == "protocol.smoke"
        trace = client.tool("ak820_trace", {"action": "start", "device_session_id": session, "mode": "metadata", "max_bytes": 4096, "max_seconds": 10})["data"]
        trace_id = trace["trace_id"]
        client.tool("ak820_read", {"device_session_id": session, "section": "storage"})
        running = client.tool("ak820_trace", {"action": "status", "trace_id": trace_id})["data"]
        assert running["records"] >= 1 and running["replayable"] is False
        page = client.resource(trace["resource_uri"])
        assert page["records"] and all("payload" not in record for record in page["records"])
        stopped = client.tool("ak820_trace", {"action": "stop", "trace_id": trace_id})["data"]
        assert stopped["state"] == "stopped"
        client.tool("ak820_read", {"device_session_id": session, "section": "connection"})
        assert client.tool("ak820_trace", {"action": "status", "trace_id": trace_id})["data"]["records"] == stopped["records"]
        client.tool("ak820_operation", {"action": "cancel", "operation_id": operation})
        client.tool("ak820_session", {"action": "close", "device_session_id": session})
        assert client.tool("ak820_operation", {"action": "status", "operation_id": operation})["data"]["lease_held"] is False
        client.tool("ak820_read", {"device_session_id": session, "section": "storage"}, "SESSION_STALE")
    finally:
        client.close()


def exercise_hid_metadata(binary, version, default=False):
    """Launch the real backend without requesting discovery or any device access."""
    client = Client(binary, version, backend=None if default else "hid")
    try:
        assert {tool["name"] for tool in client.request("tools/list", {})["tools"]} == TOOLS
        resources = client.request("resources/list", {})["resources"]
        assert "ak820://catalog" in {r["uri"] for r in resources}
        server = client.resource("ak820://server")
        assert server["backend"] == "hid" and server["access"] == "read-only", server
        info = client.tool("ak820_application", {"action": "about"})["data"]
        assert info["version"] and not info["network_accessed"] and not info["synthetic"]
        assert not info["key_tester"]["input_exposed"] and info["key_tester"]["demo"]
        report = client.tool("ak820_application", {"action": "report"})["data"]
        assert report["application"] == info["version"] and report["format"] == "ak820-support-1"
        assert not report["checks"]["device_session"] and not report["checks"]["physical_behavior_verified"]
        assert report["verified_firmware"] is None and report["operation"] is None
        assert report["issue_url"] == "https://github.com/dvino/ak-configurator/issues/new"
        for field in ("path", "operation_id"):
            client.tool("ak820_application", {"action": "report", field: "private"}, "INVALID_ARGUMENT")
        client.tool("ak820_application", {"action": "check"}, "authorization_denied")
        client.tool("ak820_startup", {"action": "clear_device", "revision": "0"}, "authorization_denied")
        assert_catalog(client.resource("ak820://catalog"))
        assert_denials(client)
        result = client.request("tools/call", {"name": "ak820_tests", "arguments": {"action": "list"}})
        assert not result.get("isError"), result
        value = result["structuredContent"]
        assert value["backend"] == "hid" and value["error"] is None, value
        assert value["verification"]["setters_sent"] == 0
        assert {suite["suite_id"] for suite in value["data"]["suites"]} == {"protocol.smoke"}
    finally:
        client.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--production-binary", type=Path,
                        help="Optional mcp build without the development mock feature")
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    from test_mcp_editors import exercise_editors, exercise_control_preferences
    from test_mcp_keyboard import exercise_keyboard, exercise_local_controls
    for version in VERSIONS:
        for access, check in [("read-only",exercise_editors), ("control",exercise_control_preferences)]:
            client=Client(binary,version,access=access)
            try:
                check(client)
                exercise_local_controls(client, access == "control")
            finally:
                client.close()
            for expose in (False, True):
                client = Client(binary, version, access=access, expose=expose)
                try:
                    exercise_keyboard(client, access == "control")
                finally:
                    client.close()
        exercise(binary, version)
        exercise_hid_metadata(binary, version)
        exercise_hid_metadata(binary, version, default=True)
    for flags in [("--mcp-stdio", "--mcp-backend=mock", "--mcp-backend=hid"),
                  ("--mcp-stdio", "--mcp-access=write"),
                  ("--mcp-stdio", "--mcp-access=read-only", "--mcp-access=read-only"),
                  ("--mcp-stdio", "--mcp-backend=mock", "--mcp-backend=mock"),
                  ("--mcp-backend=mock",),
                  ("--mcp-stdio", "--mcp-stdio"),
                  ("--mcp-stdio", "--mcp-expose-bindings", "--mcp-expose-bindings"),
                  ("--mcp-stdio", "--mcp-arbitrary=1")]:
        invalid = subprocess.run([str(binary), *flags], input="", capture_output=True,
                                 text=True, encoding="utf-8", timeout=5)
        assert invalid.returncode != 0 and not invalid.stdout.strip(), f"Invalid startup accepted or contaminated stdout: {flags}"
    if args.production_binary:
        production = args.production_binary.resolve(strict=True)
        for version in VERSIONS:
            exercise_hid_metadata(production, version)
        rejected = subprocess.run([str(production), "--mcp-stdio", "--mcp-backend=mock"],
                                  input="", capture_output=True, text=True, encoding="utf-8", timeout=5)
        assert rejected.returncode != 0 and not rejected.stdout.strip(), "Production build accepted mock backend or contaminated stdout"
        print("Production MCP metadata launch and mock-backend rejection passed; no hardware calls requested")
    print("MCP stdio synthetic contract and HID metadata-only checks passed for " + ", ".join(VERSIONS))


if __name__ == "__main__":
    main()
