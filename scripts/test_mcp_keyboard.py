"""End-to-end client checks. Only the explicit in-memory mock may run these."""
import json
import time

from test_mcp_editors import _call, VIAL, BOARD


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


def exercise_annotations(client, control):
    def call(action, error=None, **args):
        return client.tool("ak820_annotations", {"action": action, **args}, error)["data"]

    call("read", "INVALID_ARGUMENT", target="layer", field="name", path="rejected")
    if not client.expose:
        call("read", "authorization_denied", target="macro", field="name")
        call("set_color", "authorization_denied", index=0, value=42, revision="stale")
        return
    for target, count in (("layer", 6), ("macro", 16), ("tap_dance", 8), ("combo", 8),
                          ("key_override", 8), ("alt_repeat", 8)):
        for field in (["name"] if target == "layer" else ["name", "description"]):
            route = dict(target=target, field=field)
            before = call("read", **route)
            assert len(before["values"]) == count
            update = dict(**route, revision=before["revision"], value="Тест", index=count - 1)
            if not control:
                call("set_text", "authorization_denied", **update)
                continue
            call("set_text", "INVALID_ANNOTATION", **{**update, "value": "a" * 121})
            call("set_text", "INVALID_ANNOTATION", **{**update, "index": count})
            changed = call("set_text", **update)
            call("set_text", "INVALID_ANNOTATION", **update)
            assert changed == call("read", **route) and changed["values"][-1] == "Тест"
            cleared = call("clear", **route, index=count - 1, revision=changed["revision"])
            assert cleared["values"] == before["values"]
    if control:
        initial = call("read", target="combo", field="color")
        changed = call("set_color", index=0, value=0x123456, revision=initial["revision"])
        assert changed["values"][0] == 0x123456
        call("set_color", "INVALID_ANNOTATION", index=1, value=0x123456, revision=changed["revision"])
        call("set_color", "INVALID_ANNOTATION", index=1, value=0x1000000, revision=changed["revision"])


def exercise_keyboard(client, control):
    assert client.backend == "mock"
    assert client.resource("ak820://server")["access"] == ("control" if control else "read-only")
    exercise_annotations(client, control)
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
        assert "tour" not in help_result["data"]
        guided = client.tool("ak820_help", {"language": language, "query": query, "tour": True})["data"]
        assert guided["topics"] == help_result["data"]["topics"]
        steps = guided["tour"]
        assert len(steps) == 5 and all(set(step) == {"title", "text"} for step in steps)
        assert "Esc" in steps[1]["text"] and ".ak820project.json" in steps[3]["text"]
        assert ("слой" if language == "ru" else "layer") in steps[2]["text"].lower()
        assert "F1" in steps[-1]["text"] and ".entlayout" not in str(steps)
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
            client.tool(tool, {**session, "action": "start", **extra, "settings_copy": "/tmp/report"}, "INVALID_ARGUMENT")
            client.tool(tool, {**session, "action": "start", **extra, "settings_copy": "choose_file", "path": "/tmp/report"}, "INVALID_ARGUMENT")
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
    assert len(read("settings")["qsid"]) == 30
    key = dict(kind="key", layer=0, row=0, column=0, binding=4)
    assert perform("history")["undo_depth"] == 0
    if not control:
        for action, args in [("unlock", {}), ("lock", {}), ("apply", {"edit": key}),
                             ("undo", {"revision": 0}), ("redo", {"revision": 0}),
                             ("renew_playback", {"operation_id": "no", "playback_revision": 0, "duration_ms": 500}),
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
    if initial["sync_caps_word_supported"]:
        _call(client, "ak820_preferences", {"action": "set", "revision": initial["revision"],
                                            "sync_caps_word": True})
        sampled = _call(client, "ak820_preferences", {"action": "input_language"})
        assert sampled["sync_caps_word"] and not sampled["enabled"] and sampled["mode"] == "normal"
        sync_only = perform("follow_layout", duration_ms=250)
        assert sync_only["frames"] == 0 and sync_only["indicator"]["updates"] == 1
        initial = _call(client, "ak820_preferences", {"action": "read"})
    _call(client, "ak820_preferences", {"action": "set", "revision": initial["revision"],
                                        "indicator_enabled": True, "indicator_english": "breathing"})
    current = _call(client, "ak820_preferences", {"action": "input_language"})
    assert current == {"language": "en", "enabled": True, "available": True,
                       "mode": "breathing", "synthetic": True,
                       "sync_caps_word": initial["sync_caps_word_supported"],
                       "sync_caps_word_supported": initial["sync_caps_word_supported"]}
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
        dict(kind="combo", index=2, keys=[4, 5, 6, 7], output=0x5221),
        dict(kind="alt_repeat", index=7, keycode=4, alt_keycode=5, allowed_mods=3, options=10),
        dict(kind="tap_dance", index=5, outputs=[4, 5, 6, 7], term=250),
        dict(kind="key_override", index=6, trigger=4, replacement=7, layers=63,
             trigger_mods=1, negative_mod_mask=0, suppressed_mods=0, options=7),
        dict(kind="qsid", id=2, value=42),
        dict(kind="qsid", namespace="ak820", id=24, value=16),
        dict(kind="qsid", namespace="ak820", id=25, value=0),
        dict(kind="qsid", namespace="vial", id=24, value=1),
        dict(kind="qsid", namespace="vial", id=25, value=456),
        dict(kind="rgb", effect=6, speed=45, hue=12, saturation=146, brightness=60),
        dict(kind="rgb", effect=2, speed=90, hue=35, saturation=154, brightness=128, save=True),
    ]
    for edit in edits:
        result = perform("apply", edit=edit)
        assert result["scope"] == "simulation"
        if edit["kind"] == "macros":
            assert result["undoable"] == client.expose
    history = perform("history")
    count = len(edits) - 1 if client.expose else len(edits) - 5
    assert history["undo_depth"] == count and history["redo_depth"] == 0
    assert "macros" not in history and "bindings" not in history
    rev = history["revision"]
    perform("undo", "HISTORY_STALE", revision=rev - 1)
    assert perform("lock")["unlocked"] is False
    perform("undo", "DEVICE_LOCKED", revision=rev)
    assert perform("unlock")["unlocked"]
    for _ in range(count):
        result = perform("undo", revision=rev)
        rev += 1
        assert result["history"]["revision"] == rev
    perform("undo", "HISTORY_EMPTY", revision=rev)
    assert perform("history")["redo_depth"] == count
    assert read("rgb")["effect"] == 0
    if client.expose:
        assert read("macros")["lengths"] == [0] * 16
    for _ in range(count):
        rev = perform("redo", revision=rev)["history"]["revision"]
    perform("redo", "HISTORY_EMPTY", revision=rev)
    assert read("rgb")["effect"] == 2
    assert read("macros") == {"count": 16, "lengths": [3] + [0] * 15}
    assert read("layout")["redacted"]
    if client.expose:
        keys = read("layout", include_values=True, layer=0)["keys"]
        assert next(k["binding"] for k in keys if k["row"] == k["column"] == 0) == 4
        encoders = read("layout", include_values=True, layer=2)["encoders"]
        assert {e["direction"]: e["binding"] for e in encoders} == {"counterclockwise": 9, "clockwise": 7}
        assert read("combos", include_values=True)["entries"][2]["output"] == 0x5221
        assert read("alt_repeat", include_values=True)["entries"][7]["alt_keycode"] == 5
        assert read("tap_dance", include_values=True)["entries"][5]["tapping_term"] == 250
        assert read("key_overrides", include_values=True)["entries"][6]["replacement"] == 7
        first = read("macros", include_values=True, slot=0)
        assert first["actions"] == [{"kind": "tap", "value": 4}] and first["next"] is None
        # Short-form AK820 operands must survive typed reads and both history directions.
        steps = [{"kind": op, "value": code} for code in (1, 0xBF, 0xC0, 0xC1, 0xC2)
                 for op in ("tap", "down", "up")]
        short_edit = dict(kind="macros", slots=[steps] + [[]] * 15)
        assert perform("apply", edit=short_edit)["scope"] == "simulation"
        assert read("macros", include_values=True, slot=0)["actions"] == steps
        rev = perform("history")["revision"]
        perform("undo", revision=rev)
        assert read("macros", include_values=True, slot=0)["actions"] == first["actions"]
        perform("redo", revision=rev + 1)
        assert read("macros", include_values=True, slot=0)["actions"] == steps
        for invalid in (0, 0xC3, 0xCC):
            bad = dict(kind="macros", slots=[[{"kind": "tap", "value": invalid}]] + [[]] * 15)
            perform("apply", "INVALID_EDIT", edit=bad)
        assert read("macros", include_values=True, slot=0)["actions"] == steps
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
    settings = {(r["namespace"], r["id"]): r["value"] for r in read("settings")["qsid"]}
    assert settings["vial", 2] == 42
    assert (settings["vial", 24], settings["vial", 25]) == (1, 456)
    assert (settings["ak820", 24], settings["ak820", 25]) == (16, 0)
    for namespace, rows in (("vial", VIAL), ("ak820", BOARD)):
        for setting, (low, high, _) in rows.items():
            for value in (high, low):
                assert perform("apply", edit=dict(kind="qsid", namespace=namespace, id=setting, value=value))["scope"] == "simulation"
                values = {(r["namespace"], r["id"]): r["value"] for r in read("settings")["qsid"]}
                assert len(values) == 30 and values[namespace, setting] == value
            perform("apply", "INVALID_EDIT", edit=dict(kind="qsid", namespace=namespace, id=setting, value=high + 1))
    for setting in BOARD:
        perform("apply", "INVALID_EDIT", edit=dict(kind="qsid", id=setting, value=1))
    perform("apply", "INVALID_EDIT", edit=dict(kind="qsid", namespace="ak820", id=24, value=3))
    submit("apply", error="INVALID_ARGUMENT", edit=dict(kind="qsid", namespace="unknown", id=2, value=1))
    slots = [[{"kind": "text", "value": "a" * 4080}]] + [[]] * 15
    assert perform("apply", edit=dict(kind="macros", slots=slots))["scope"] == "simulation"
    assert read("macros")["lengths"] == [4080] + [0] * 15
    slots[0][0]["value"] += "a"
    perform("apply", "INVALID_EDIT", edit=dict(kind="macros", slots=slots))
    assert read("macros")["lengths"] == [4080] + [0] * 15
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
    for source in [{"kind": "layered"},
                   {"kind": "layered", "applications": True, "openrgb_port": 6742},
                   {"kind": "layered", "audio": {}}]:
        perform("play", "SIMULATION_ONLY", revision=2, source=source, duration_ms=110)
    for source in [{"kind": "layered", "applications": "true"},
                   {"kind": "layered", "openrgb_port": 65536},
                   {"kind": "layered", "extra": True}, {"kind": "open_rgb"}]:
        submit("play", error="INVALID_ARGUMENT", revision=2, source=source, duration_ms=110)
    def playing_progress(accepted, revision):
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            status = client.tool("ak820_operation", {
                "action": "status", "operation_id": accepted["data"]["operation_id"]})["data"]
            assert status["state"] == "running", status
            detail = status.get("progress", {})
            if detail.get("playback_revision") == revision:
                return detail
            time.sleep(0.01)
        raise AssertionError("Playback change not observed")

    visual = dict(display="pulse", colors="ice", color=[155, 32, 99])
    music = submit("play", revision=2, source={"kind": "spectrum_test"}, duration_ms=3000)
    operation = music["data"]["operation_id"]
    assert playing_progress(music, 0)["music"]["display"] == "spectrum"
    submit("update_music", error="PLAYBACK_INACTIVE", operation_id="old", playback_revision=0, **visual)
    submit("update_music", error="INVALID_ARGUMENT", operation_id=operation, playback_revision=0,
           **visual, automatic_gain=False)
    client.tool("ak820_keyboard", {**session, "session_generation": session["session_generation"] + 1,
                "command": {"action": "update_music", "operation_id": operation, "playback_revision": 0, **visual}},
                "SESSION_STALE")
    assert submit("update_music", operation_id=operation, playback_revision=0, **visual)["data"]["queued"]
    submit("update_music", error="PLAYBACK_STALE", operation_id=operation, playback_revision=0, **visual)
    assert playing_progress(music, 1)["music"] == visual
    for invalid in [0, 100, 3600001]:
        submit("renew_playback", error="INVALID_ARGUMENT", operation_id=operation, playback_revision=1,
               duration_ms=invalid)
    renewed = submit("renew_playback", operation_id=operation, playback_revision=1, duration_ms=3600000)
    assert renewed["data"]["playback_revision"] == 2
    assert playing_progress(music, 2)["duration_ms"] >= 3600000
    client.tool("ak820_operation", {"action": "cancel", "operation_id": operation})
    _wait(client, music, "CANCELLED")
    submit("update_music", error="PLAYBACK_INACTIVE", operation_id=operation, playback_revision=2, **visual)
    playing = submit("play", revision=2, source={"kind": "scene"}, duration_ms=20000)
    assert playing_progress(playing, 0)["music"] is None
    submit("update_music", error="INVALID_LIGHTING", operation_id=playing["data"]["operation_id"],
           playback_revision=0, **visual)
    submit("lock", error="OPERATION_BUSY")
    client.tool("ak820_operation", {"action": "cancel", "operation_id": playing["data"]["operation_id"]})
    _wait(client, playing, "CANCELLED")
    assert perform("lights_off")["volatile"]
    assert set(perform("read_palette")["preset"]["hsv_hex"]) == {"0"}
    assert perform("restore_effect")["restored"]
    assert lighting("unbind_app", revision=2, index=0)["revision"] == 3
    assert lighting("set_preset", revision=3, preset="studio")["revision"] == 4
    for action in ("preview", "preview_app", "export_frame"):
        result = lighting(action, revision=4, elapsed_ms=730, local_minute=765)
        assert result["synthetic_inputs"] is True, result
    perform("show_frame", "INVALID_LIGHTING", revision=4, elapsed_ms=100)
    assert read("rgb")["effect"] == 2
    close(session)
    session = connect("full")
    assert not perform("unlock_status")["unlocked"]
    assert perform("history")["undo_depth"] == 0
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
    app("open_key_tester", "INVALID_ARGUMENT")
    app("open_key_tester", "INVALID_ARGUMENT", confirm_open_window=True, path="/rejected")
    app("open_key_tester", "INVALID_ARGUMENT", confirm_open_window=True, language="xx")
    if control:
        app("open_key_tester", "INVALID_ARGUMENT", confirm_open_window=False)
        request = app("open_key_tester", confirm_open_window=True, language="russian")
        assert _wait(client, request)["data"] == {"synthetic": True, "window_open": True, "input_exposed": False}
        report = app("report", operation_id=request["data"]["operation_id"])["data"]
        assert report["operation"] == {"stage": "key_tester", "state": "completed", "reason": None}
        assert request["data"]["operation_id"] not in str(report)
        _wait(client, app("open_key_tester", confirm_open_window=True), "OPERATION_BUSY")
        assert _wait(client, app("close_key_tester"))["data"]["window_open"] is False
    else:
        app("open_key_tester", "authorization_denied", confirm_open_window=True)
        app("close_key_tester", "authorization_denied")
    app("check", "INVALID_ARGUMENT", url="invalid")
    app("install", "INVALID_ARGUMENT")
    app("download", "INVALID_ARGUMENT", offer_id="unknown", path="not-allowed")
    def preferences(action, error=None, **args):
        return client.tool("ak820_preferences", {"action": action, **args}, error)

    folder = preferences("backup_folder")["data"]
    assert set(folder) == {"revision", "custom", "synthetic"} and not folder["custom"]
    rule = preferences("usb_rule")["data"]
    assert rule == {"supported": True, "installed": False, "synthetic": True}
    for action, confirmation in (("choose_backup_folder", "confirm_folder_dialog"),
                                 ("install_usb_rule", "confirm_usb_rule")):
        args = {"revision": folder["revision"], confirmation: True}
        preferences(action, "INVALID_ARGUMENT", revision=folder["revision"])
        preferences(action, "INVALID_ARGUMENT", **args, path="rejected")
        if not control:
            preferences(action, "authorization_denied", **args)
            continue
        _wait(client, preferences(action, **{**args, confirmation: False}), "PREFERENCES_UNAVAILABLE")
        _wait(client, preferences(action, **{**args, "revision": "stale"}), "PREFERENCES_UNAVAILABLE")
        result = _wait(client, preferences(action, **args))["data"]
        if action == "choose_backup_folder":
            assert result["custom"] and not result["cancelled"]
            assert set(result) == {"revision", "custom", "synthetic", "cancelled"}
            preferences("reset_backup_folder", "PREFERENCES_UNAVAILABLE", revision=folder["revision"])
            assert preferences("backup_folder")["data"]["custom"]
            folder = preferences("reset_backup_folder", revision=result["revision"])["data"]
            assert not folder["custom"]
        else:
            assert result["installed"] and preferences("usb_rule")["data"] == result
    if not control:
        preferences("reset_backup_folder", "authorization_denied", revision=folder["revision"])
        assert preferences("backup_folder")["data"] == folder
        assert preferences("usb_rule")["data"] == rule
    current = preferences("read")["data"]
    for action in ("export", "import"):
        args = {"confirm_file_dialog": True, "revision": current["revision"]}
        preferences(action, "INVALID_ARGUMENT", **args, path="/rejected")
        preferences(action, "INVALID_ARGUMENT", **args, contents="rejected")
        preferences(action, "INVALID_ARGUMENT", revision=current["revision"])
        if not control:
            preferences(action, "authorization_denied", **args)
            continue
        _wait(client, preferences(action, **{**args, "confirm_file_dialog": False}), "PREFERENCES_UNAVAILABLE")
        _wait(client, preferences(action, **{**args, "revision": "stale"}), "PREFERENCES_UNAVAILABLE")
        if action == "import":
            changed = preferences("set", revision=current["revision"], theme="dark" if current["theme"] != "dark" else "light",
                                  diagnostics_enabled=not current["diagnostics_enabled"])["data"]
            _wait(client, preferences(action, **args), "PREFERENCES_UNAVAILABLE")
            args["revision"] = changed["revision"]
        result = _wait(client, preferences(action, **args))["data"]
        updated = preferences("read")["data"]
        assert result == {"revision": updated["revision"], "backup_created": action == "import",
                          "cancelled": False, "synthetic": True}
        if action == "export":
            assert updated == current
        else:
            assert updated["theme"] == current["theme"] and updated["diagnostics_enabled"] == changed["diagnostics_enabled"]
            preferences("set", revision=updated["revision"], diagnostics_enabled=current["diagnostics_enabled"])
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
