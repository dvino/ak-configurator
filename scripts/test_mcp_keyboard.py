"""End-to-end client checks. Only the explicit in-memory mock may run these."""
import json
import time

from test_mcp_editors import _call


def _wait(client, accepted, error=None):
    assert accepted["status"] == "accepted"
    operation = accepted["data"]["operation_id"]
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline:
        status = client.tool("ak820_operation", {"action": "status", "operation_id": operation})["data"]
        if status["state"] == "running":
            time.sleep(0.005)
            continue
        result = status["result"]
        assert result["backend"] == "mock" and result["evidence"] == "host_model"
        assert result["verification"]["setters_sent"] == 0
        assert not result["verification"]["physical_behavior_validated"]
        if error is not None:
            assert result["error"]["code"] == error, result
        else:
            assert status["state"] == "completed" and not result["error"], result
        return result
    raise AssertionError("Synthetic command did not finish")


def exercise_keyboard(client, control):
    assert client.backend == "mock"
    assert client.resource("ak820://server")["access"] == ("control" if control else "read-only")
    client.tool("ak820_devices", {"refresh": True})

    def connect(load):
        opened = _wait(client, client.tool("ak820_session", {
            "action": "open", "load": load, "device_id": "mock-1"}))
        assert opened["image"]["status"] == "synthetic"
        return {key: opened[key] for key in ("device_session_id", "session_generation")}

    def close(session):
        client.tool("ak820_session", {"action": "close", "device_session_id": session["device_session_id"]})

    def read(section, error=None, **args):
        reply = client.tool("ak820_read", {
            "device_session_id": session["device_session_id"], "section": section, **args}, error)
        if error is not None:
            return
        return reply["data"]["value"]

    def submit(action, *, error=None, **args):
        return client.tool("ak820_keyboard", {
            **session, "command": {"action": action, **args}}, error)

    def perform(action, error=None, **args):
        return _wait(client, submit(action, **args), error)["data"]

    for language, query in [("en", "caps word"), ("ru", "клавиши")]:
        help_result = client.tool("ak820_help", {"language": language, "query": query})
        assert help_result["evidence"] == "local_help" and help_result["data"]["topics"]
        for topic in help_result["data"]["topics"]:
            content = (topic["title"] + " " + topic["text"]).lower()
            assert all(word in content for word in query.split())
    client.tool("ak820_help", {"language": "en", "query": "x" * 513}, "INVALID_ARGUMENT")
    session = connect("diagnostics")
    perform("unlock_status", "FULL_READ_REQUIRED")
    client.tool("ak820_update", {**session, "action": "check"}, "FULL_READ_REQUIRED")
    close(session)
    stale = session
    session = connect("full")
    assert session["session_generation"] > stale["session_generation"]
    assert session["device_session_id"] != stale["device_session_id"]
    _wait(client, client.tool("ak820_keyboard", {
        **stale, "command": {"action": "unlock_status"}}), "SESSION_STALE")
    _wait(client, client.tool("ak820_keyboard", {
        **session, "session_generation": 0, "command": {"action": "unlock_status"}}), "SESSION_STALE")
    submit("raw", error="INVALID_ARGUMENT", data=[1, 2, 3])
    submit("lock", error="INVALID_ARGUMENT", bypass=True)
    assert read("capabilities")["control"] is control
    for tool in ("ak820_update", "ak820_backup", "ak820_restore", "ak820_reset"):
        client.tool(tool, {**stale, "action": "check"}, "SESSION_STALE")
        status = client.tool(tool, {**session, "action": "check"})
        assert status["data"]["available"] is False
        assert status["data"]["reason"] == "no_approved_operation"
        assert status["session_generation"] == session["session_generation"]
        assert status["data"]["synthetic"] is True
        if tool in ("ak820_restore", "ak820_reset"):
            assert status["data"]["safety_backup"] is True
            assert status["data"]["physical_confirmation"] == {
                "keys": ["Esc", "Left Ctrl"], "seconds": 3, "release_first": True}
        if tool == "ak820_reset":
            assert status["data"]["changes_firmware"] is False
            assert "macros" in status["data"]["resets"]
            client.tool(tool, {**session, "action": "start", "skip_backup": True}, "INVALID_ARGUMENT")
            repair = {**session, "action": "clear_interrupted_macros"}
            client.tool(tool, {**repair, "skip_unlock": True}, "INVALID_ARGUMENT")
            if control:
                _wait(client, client.tool(tool, repair), "NO_INTERRUPTED_MACROS")
            else:
                client.tool(tool, repair, "authorization_denied")
        if tool == "ak820_update":
            assert status["data"]["target"] is None
            assert status["data"]["physical_confirmation"] == {
                "keys": ["Esc", "Left Ctrl"], "seconds": 3, "release_first": True}
        client.tool(tool, {**session, "action": "check", "path": "/ignored"}, "INVALID_ARGUMENT")
        if tool == "ak820_backup":
            client.tool(tool, {**session, "action": "list"}, "IMAGE_POLICY")
            delete = {**session, "action": "delete", "backup_id": "f" * 64}
            client.tool(tool, delete, "INVALID_ARGUMENT")
            client.tool(tool, {**delete, "confirm_delete": "true"}, "INVALID_ARGUMENT")
            client.tool(tool, {**delete, "confirm_delete": True, "path": "/ignored"}, "INVALID_ARGUMENT")
            client.tool(tool, {**delete, "confirm_delete": True}, "IMAGE_POLICY")
            client.tool(tool, {**session, "action": "inspect", "backup_id": "f" * 64}, "IMAGE_POLICY")
            if control:
                _wait(client, client.tool(tool, {**session, "action": "create"}), "IMAGE_POLICY")
            else:
                client.tool(tool, {**session, "action": "create"}, "authorization_denied")
            continue
        extra = {"backup_id": "f" * 64} if tool == "ak820_restore" else {}
        if tool == "ak820_restore":
            client.tool(tool, {**session, "action": "compare"}, "INVALID_ARGUMENT")
            comparison = {**session, "action": "compare", **extra}
            client.tool(tool, {**comparison, "path": "/ignored"}, "INVALID_ARGUMENT")
            if control:
                _wait(client, client.tool(tool, comparison), "IMAGE_POLICY")
            else:
                client.tool(tool, comparison, "authorization_denied")
        if tool == "ak820_update":
            client.tool(tool, {**session, "action": "start"}, "INVALID_ARGUMENT")
            extra = {"offer_id": "f" * 64, "reset_settings": True}
            for field, value in extra.items():
                client.tool(tool, {**session, "action": "check", field: value}, "INVALID_ARGUMENT")
                client.tool(tool, {**session, "action": "start", field: value}, "INVALID_ARGUMENT")
            client.tool(tool, {**session, "action": "start", **extra, "reset_settings": "true"}, "INVALID_ARGUMENT")
        args = {**session, "action": "start", **extra}
        if control:
            _wait(client, client.tool(tool, args), "IMAGE_POLICY")
            _wait(client, client.tool(tool, {**args, "session_generation": 0}), "SESSION_STALE")
        else:
            client.tool(tool, args, "authorization_denied")
        for field in ("skip_unlock", "raw", "image_path", "rollback", "profile"):
            client.tool(tool, {**args, field: True}, "INVALID_ARGUMENT")
    assert not read("capabilities")["writes"]
    assert not perform("unlock_status")["unlocked"]
    palette = perform("read_palette")["preset"]
    assert palette["format"] == "ak820-direct-ram-1"
    assert client.resource("ak820://server")["expose_bindings"] is client.expose
    assert read("layout") == {"redacted": True, "layers": 6, "keys_per_layer": 83, "encoder_directions": 2}
    for section in ("combos", "tap_dance", "key_overrides"):
        assert read(section) == {"redacted": True, "count": 8}
    assert read("macros") == {"count": 16, "lengths": [0] * 16}
    read("macros", "INVALID_ARGUMENT", slot=0)
    if not client.expose:
        read("macros", "authorization_denied", include_values=True, slot=0)
        read("layout", "authorization_denied", include_values=True, layer=0)
        for section in ("combos", "tap_dance", "key_overrides"):
            read(section, "authorization_denied", include_values=True)
    else:
        for i in range(6):
            layer = read("layout", include_values=True, layer=i)
            assert layer["layer"] == i and len(layer["keys"]) == 83
            assert [key["index"] for key in layer["keys"]] == list(range(83))
            assert sorted(key["led"] for key in layer["keys"] if key["led"] is not None) == list(range(82))
        assert not read("macros", include_values=True, slot=1)["actions"]
        for section, args in [("layout", {}), ("layout", {"layer": 6}), ("macros", {"slot": 16}),
                              ("macros", {"slot": 0, "offset": 1}), ("identity", {}),
                              ("combos", {"layer": 2}), ("macros", {"slot": 0, "layer": 2})]:
            read(section, "INVALID_ARGUMENT", include_values=True, **args)
    assert len(read("settings")["qsid"]) == 10
    key = dict(kind="key", layer=0, row=0, column=0, binding=4)
    if not control:
        for action, args in [("unlock", {}), ("lock", {}), ("apply", {"edit": key}),
                             ("show_frame", {"revision": 0, "elapsed_ms": 0}),
                             ("load_palette", {"preset": json.dumps(palette)}),
                             ("follow_layout", {"duration_ms": 200}),
                             ("indicator", {"mode": "on"})]:
            submit(action, error="authorization_denied", **args)
        close(session)
        return
    perform("follow_layout", "INVALID_ARGUMENT", duration_ms=0)
    perform("follow_layout", "INDICATOR_DISABLED", duration_ms=200)
    initial = _call(client, "ak820_preferences", {"action": "read"})
    _call(client, "ak820_preferences", {"action": "set", "revision": initial["revision"],
                                        "indicator_enabled": True, "indicator_english": "breathing"})
    current = _call(client, "ak820_preferences", {"action": "input_language"})
    assert current == {"language": "en", "enabled": True, "available": True,
                       "mode": "breathing", "synthetic": True}
    tracked = perform("follow_layout", duration_ms=250)
    assert tracked["frames"] == 0 and tracked["indicator"] == {
        "available": True, "updates": 1, "expires_automatically": True}
    perform("apply", "DEVICE_LOCKED", edit=key)
    assert perform("unlock")["unlocked"] and read("settings")["vial_lock"]["unlocked"]
    assert perform("indicator", mode="breathing")["volatile"]
    perform("apply", "INVALID_EDIT", edit={**key, "layer": 6})
    submit("apply", error="INVALID_ARGUMENT", edit={**key, "extra": True})
    perform("apply", "INVALID_EDIT", edit={"kind": "macros", "slots": []})
    edits = [
        key, dict(kind="encoder", layer=2, direction="counterclockwise", binding=9),
        dict(kind="encoder", layer=2, direction="clockwise", binding=7),
        dict(kind="macros", slots=[[{"kind": "tap", "value": 4}]] + [[]] * 15),
        dict(kind="combo", index=2, keys=[4, 5, 0, 0], output=6),
        dict(kind="tap_dance", index=5, outputs=[4, 5, 6, 7], term=250),
        dict(kind="key_override", index=6, trigger=4, replacement=7, layers=63,
             trigger_mods=1, negative_mod_mask=0, suppressed_mods=0, options=7),
        dict(kind="qsid", id=2, value=42),
        dict(kind="rgb", effect=6, speed=45, hue=12, saturation=146, brightness=60),
        dict(kind="rgb", effect=2, speed=90, hue=35, saturation=154, brightness=128, save=True),
    ]
    for edit in edits:
        assert perform("apply", edit=edit)["scope"] == "simulation"
    assert read("macros") == {"count": 16, "lengths": [3] + [0] * 15}
    assert read("layout")["redacted"]
    if client.expose:
        keys = read("layout", include_values=True, layer=0)["keys"]
        assert next(k["binding"] for k in keys if k["row"] == k["column"] == 0) == 4
        encoders = read("layout", include_values=True, layer=2)["encoders"]
        assert {e["direction"]: e["binding"] for e in encoders} == {"counterclockwise": 9, "clockwise": 7}
        assert read("combos", include_values=True)["entries"][2]["output"] == 6
        assert read("tap_dance", include_values=True)["entries"][5]["tapping_term"] == 250
        assert read("key_overrides", include_values=True)["entries"][6]["replacement"] == 7
        first = read("macros", include_values=True, slot=0)
        assert first["actions"] == [{"kind": "tap", "value": 4}] and first["next"] is None
        actions = [{"kind": "tap", "value": 4}] * 64 + [{"kind": "text", "value": "example"}]
        edit = dict(kind="macros", slots=[actions, [{"kind": "text", "value": "other"}]] + [[]] * 14)
        assert perform("apply", edit=edit)["scope"] == "simulation"
        first = read("macros", include_values=True, slot=0)
        assert len(first["actions"]) == 64 and first["next"] == 64
        last = read("macros", include_values=True, slot=0, offset=first["next"])
        assert last["actions"] == actions[64:] and last["next"] is None
        assert "other" not in json.dumps(first) + json.dumps(last)
        assert "example" not in json.dumps(read("macros"))
    else:
        read("macros", "authorization_denied", include_values=True, slot=0)
    assert next(row["value"] for row in read("settings")["qsid"] if row["id"] == 2) == 42
    assert read("rgb")["brightness"] == 128
    assert not perform("lock")["unlocked"]
    perform("apply", "DEVICE_LOCKED", edit=key)
    perform("apply", "DEVICE_LOCKED", edit=edits[-1])
    submit("apply", error="INVALID_ARGUMENT", edit={**edits[-1], "save": "true"})

    def lighting(action, **kwargs):
        return _call(client, "ak820_lighting", {"action": action, **kwargs})

    assert "game" in lighting("presets")["presets"]
    assert lighting("set_preset", revision=0, preset="aurora")["revision"] == 1
    assert lighting("bind_app", revision=1, executable="game.exe", preset="game")["index"] == 0
    assert lighting("apps")["apps"][0]["preset"] == "game"
    def preview(executable):
        return lighting("preview_app", revision=2, executable=executable, elapsed_ms=500, local_minute=60)
    assert preview("game.exe")["active"] == 0
    assert preview("editor.exe")["active"] is None
    assert preview("editor.exe")["colors"] == preview(None)["colors"]
    assert preview("game.exe")["colors"] != preview(None)["colors"]
    perform("show_frame", "INVALID_LIGHTING", revision=1, elapsed_ms=100)
    assert perform("show_frame", revision=2, elapsed_ms=100)["restore_available"]
    assert perform("read_palette")["preset"]["hsv_hex"] != palette["hsv_hex"]
    assert read("rgb")["effect"] == 1
    assert perform("restore_effect")["restored"]
    assert read("rgb")["effect"] == 2
    perform("restore_effect", "NO_CAPTURE")
    assert perform("load_palette", preset=json.dumps(palette))["mode_changed"] is False
    perform("load_palette", "INVALID_LIGHTING", preset="{}")
    combined = perform("play", revision=2, source={"kind": "applications"}, duration_ms=210,
                       follow_layout=True)
    assert combined["frames"] >= 1 and combined["indicator"]["updates"] == 1
    for kind in ["spectrum_test", "applications", "scene"]:
        assert perform("play", revision=2, source={"kind": kind}, duration_ms=110)["frames"] >= 1
    for source in [{"kind": "system_audio"}, {"kind": "open_rgb", "port": 6742}]:
        perform("play", "SIMULATION_ONLY", revision=2, source=source, duration_ms=110)
    playing = submit("play", revision=2, source={"kind": "scene"}, duration_ms=20000)
    submit("lock", error="OPERATION_BUSY")
    client.tool("ak820_operation", {"action": "cancel", "operation_id": playing["data"]["operation_id"]})
    _wait(client, playing, "CANCELLED")
    assert perform("lights_off")["volatile"]
    assert set(perform("read_palette")["preset"]["hsv_hex"]) == {"0"}
    assert perform("restore_effect")["restored"]
    assert lighting("unbind_app", revision=2, index=0)["revision"] == 3
    close(session)
    session = connect("full")
    assert not perform("unlock_status")["unlocked"]
    perform("restore_effect", "NO_CAPTURE")
    close(session)


def exercise_local_controls(client, control):
    """Use only the in-memory backend. Never change host login settings or contact a release server."""
    assert client.backend == "mock"

    def startup(action, error=None, **args):
        return client.tool("ak820_startup", {"action": action, **args}, error)["data"]

    def app(action, error=None, **args):
        return client.tool("ak820_application", {"action": action, **args}, error)

    info = app("about")["data"]
    assert info["version"] and info["synthetic"] and not info["network_accessed"]
    app("about", "INVALID_ARGUMENT", path="not-allowed")
    app("check", "INVALID_ARGUMENT", url="invalid")
    app("install", "INVALID_ARGUMENT")
    app("download", "INVALID_ARGUMENT", offer_id="unknown", path="not-allowed")
    before = startup("read")
    revision = before["revision"]
    assert revision == client.tool("ak820_preferences", {"action": "read"})["data"]["revision"]
    assert not before["preferred_device_set"] and before["device_id"] is None
    startup("read", "INVALID_ARGUMENT", serial_number="x")
    startup("set_launch", "INVALID_ARGUMENT", revision=revision,
            launch_at_startup=True, launch_minimized=True, command="no")
    if not control:
        for action, args in [("set_launch", dict(launch_at_startup=True, launch_minimized=True)),
                             ("set_device", dict(device_id="mock-1")), ("clear_device", {})]:
            startup(action, "authorization_denied", revision=revision, **args)
        app("check", "authorization_denied")
        app("download", "authorization_denied", offer_id="none")
        assert startup("read") == before
        return

    inventory = client.tool("ak820_devices", {"refresh": True})["data"]["devices"]
    startup("set_device", "PREFERENCES_UNAVAILABLE", revision=revision, device_id="stale")
    device = inventory[0]["device_id"]
    selected = startup("set_device", revision=revision, device_id=device)
    assert selected["preferred_device_set"] and selected["device_id"] == device
    assert "serial_number" not in json.dumps(selected)
    startup("clear_device", "PREFERENCES_UNAVAILABLE", revision=revision)
    new = startup("set_launch", revision=selected["revision"], launch_at_startup=True,
                  launch_minimized=True)
    assert new["launch_at_startup"] and new["launch_minimized"]
    cleared = startup("clear_device", revision=new["revision"])
    assert cleared["device_id"] is None and not cleared["preferred_device_set"]
    assert startup("read") == cleared
    old = _wait(client, app("check"))["data"]
    assert old["synthetic"] and not old["include_prereleases"] and old["update_available"]
    latest = _wait(client, app("check", include_prereleases=True))["data"]
    assert latest["include_prereleases"] and latest["offer_id"] != old["offer_id"]
    _wait(client, app("download", offer_id=old["offer_id"]), "OFFER_STALE")
    download = _wait(client, app("download", offer_id=latest["offer_id"]))["data"]
    assert download == {"synthetic": True, "downloaded": False, "verified": False}
    assert startup("read") == cleared
