"""Synthetic, process-local MCP editor contracts; caller owns the client lifecycle."""
import base64
import json


# Public 0.7.0-beta.1 settings, keyed by namespace to keep IDs 22–25 distinct.
# Each value is (minimum, maximum, default). The default layer is one-hot.
VIAL = {
    1: (0, 15, 0), 2: (0, 10000, 40), 3: (0, 127, 0), 4: (0, 1000, 175),
    5: (0, 50, 5), 6: (0, 60000, 5000), 7: (0, 10000, 200),
    9: (0, 10000, 10), 10: (0, 10000, 20), 11: (0, 1000, 8), 12: (0, 1000, 10),
    13: (0, 1000, 30), 14: (0, 10000, 10), 15: (0, 10000, 80),
    16: (0, 1000, 8), 17: (0, 1000, 40), 18: (0, 1000, 0), 19: (0, 1000, 80),
    20: (0, 100, 5), 21: (0, 1023, 0), 22: (0, 1, 0), 23: (0, 1, 0),
    24: (0, 1, 0), 25: (0, 10000, 200), 26: (0, 1, 0), 27: (0, 10000, 0),
}
BOARD = {22: (0, 1, 1), 23: (1, 1000, 300), 24: (1, 32, 1), 25: (0, 1, 1)}


def _call(client, tool, args, error=None):
    result = client.request("tools/call", {"name": tool, "arguments": args})
    value = result.get("structuredContent")
    assert isinstance(value, dict), f"{tool}: missing structured content"
    assert value.get("format") == "ak820-mcp-result-1"
    assert value.get("backend") == "mock"
    assert value["verification"]["setters_sent"] == 0
    assert value["verification"]["physical_behavior_validated"] is False
    texts = [json.loads(c["text"]) for c in result.get("content", []) if c.get("type") == "text"]
    assert value in texts, f"{tool}: text and structured results differ"
    if error:
        assert result.get("isError") is True and value.get("error", {}).get("code") == error, (tool, value.get("error"))
    else:
        assert not result.get("isError") and value.get("error") is None, (tool, value.get("error"))
        expected = {"ak820_project": "local_project", "ak820_lighting": "local_preview", "ak820_preferences": "host_model"}
        if tool == "ak820_lighting" and args["action"] in (
                "save_desktop", "load_desktop", "load_app", "save_app", "discover_apps", "bind_discovered_app"):
            expected[tool] = "host_model"
        assert value.get("evidence") == expected[tool]
    return value.get("data")


def exercise_editors(client):
    def project(action, error=None, **args):
        return _call(client, "ak820_project", {"action": action, **args}, error)

    def lighting(action, error=None, **args):
        return _call(client, "ak820_lighting", {"action": action, **args}, error)

    assert project("status")["loaded"] is False
    project("status", "INVALID_ARGUMENT", extra=True)
    project("unknown", "INVALID_ARGUMENT")
    assert project("new", revision=0)["revision"] == 1
    identity = project("read", section="identity", offset=0, limit=1)["items"][0]
    assert identity["targetRelease"] == "v0.7.0-beta.1"
    assert identity["profileId"] == "main"
    layers = project("read", section="layers", offset=0, limit=16)
    encoders = project("read", section="encoders", offset=0, limit=16)
    assert layers["total"] > 0 and len(layers["items"][0]) == len(identity["physicalKeys"])
    assert encoders["total"] == layers["total"] and len(encoders["items"][0]) == len(identity["encoderDirections"])
    positions = []
    for offset in range(0, 83, 16):
        page = project("read", section="positions", offset=offset, limit=16)
        assert page["total"] == 83 and page["revision"] == 1
        positions.extend(page["items"])
    assert [p["index"] for p in positions] == list(range(83))
    assert sorted(p["led"] for p in positions if p["led"] is not None) == list(range(82))
    slots = lighting("mapping")["slots"]
    for i, position in enumerate(positions):
        row, col = identity["physicalKeys"][i]
        assert [row, col] == [position["row"], position["column"]]
        assert position["bindings"] == [layer[i] for layer in layers["items"]]
        assert position["factory_keycode"] == position["bindings"][0]
        if position["encoder_press"]:
            assert (row, col, position["led"]) == (13, 0, None)
        else:
            assert slots[position["led"]] == row * 8 + col
    assert [p["legend"] for p in positions if p["factory_keycode"] == 0x5221] == ["Fn"]
    # Windows ANSI text pipes either reject this UTF-8 glyph or corrupt it.
    assert [p["legend"] for p in positions if p["encoder_press"]] == ["⏯ Play"]
    project("read", "INVALID_PROJECT", section="layers", offset=0, limit=0)
    project("set_key", "INVALID_PROJECT", revision=1, layer=layers["total"], index=0, keycode=4)
    project("set_encoder", "INVALID_PROJECT", revision=1, layer=0, index=len(identity["encoderDirections"]), keycode=4)
    project("set_macro", "INVALID_ARGUMENT", revision=1, index=0, name="", description="", actions=[{"kind": "raw", "value": [1]}])
    project("set_layer_name", "INVALID_PROJECT", revision=0, layer=0, name="stale")
    project("set_layer_name", "INVALID_PROJECT", revision=1, layer=0, name="x" * 13)
    assert project("set_key", revision=1, layer=0, index=0, keycode=4)["revision"] == 2
    changed = project("read", section="positions", offset=0, limit=1)["items"][0]
    assert changed["bindings"][0] == 4 and changed["legend"] == positions[0]["legend"]
    assert project("read", section="layers", offset=0, limit=1)["items"][0][0] == 4
    assert project("undo", revision=2)["revision"] == 3
    assert project("read", section="layers", offset=0, limit=1)["items"][0] == layers["items"][0]
    project("set_encoder", "INVALID_PROJECT", revision=3, layer=0, index=0, keycode=0x5708)
    assert project("set_encoder", revision=3, layer=0, index=0, keycode=0x5707)["revision"] == 4
    assert project("read", section="encoders", offset=0, limit=1)["items"][0][0] == 0x5707
    project("set_macro", "INVALID_PROJECT", revision=4, index=0, name="test", description="", actions=[{"kind": "tap", "value": 0x5700}])
    for op in ("tap", "down", "up"):
        for code in (0, 0xff01, 0xff52):
            project("set_macro", "INVALID_PROJECT", revision=4, index=0, name="test", description="",
                    actions=[{"kind": op, "value": code}])
    assert project("set_macro", revision=4, index=0, name="test", description="", actions=[{"kind": "tap", "value": 4}])["revision"] == 5
    assert project("read", section="macros", offset=0, limit=1)["items"][0]["actions"] == [{"kind": "tap", "value": 4}]
    project("set_qsid", "INVALID_PROJECT", revision=5, qsid=65535, value=1)
    project("set_combo", "INVALID_PROJECT", revision=5, index=0, keys=[4, 5, 6, 4], output=6, name="", description="", color=0)
    project("set_combo", "INVALID_PROJECT", revision=5, index=0, keys=[4, 5, 0, 0], output=0x10cd, name="", description="", color=0)
    project("set_combo", "INVALID_PROJECT", revision=5, index=0, keys=[4, 0x01cd, 0, 0], output=6, name="", description="", color=0)
    assert project("set_combo", revision=5, index=0, keys=[4, 0xa9, 0xcd, 0xdf], output=0x01cd, name="test", description="", color=0)["revision"] == 6
    assert project("set_qsid", revision=6, qsid=2, value=42)["revision"] == 7
    project("set_tap_dance", "INVALID_PROJECT", revision=7, index=0, outputs=[0x10df, 0, 0, 0], term=200, name="test", description="")
    assert project("set_tap_dance", revision=7, index=0, outputs=[0x5221, 0xcd, 0xdf, 0x01df], term=200, name="test", description="")["revision"] == 8
    entry = {"trigger": 4, "replacement": 5, "layers": 1, "mods": 0, "negative": 0, "suppressed": 0, "options": 1}
    assert project("set_key_override", revision=8, index=0, entry=entry, name="test", description="")["revision"] == 9
    data = bytearray()
    while True:
        chunk = project("export", offset=len(data), length=1024)
        assert chunk["revision"] == 9 and chunk["offset"] == len(data)
        data.extend(base64.b64decode(chunk["data"], validate=True))
        if len(data) == chunk["total"]:
            break
        assert len(data) < chunk["total"]
    assert len(data) > 1024
    forged = json.loads(data)
    assert forged["macros"][0]["stream"] == [1, 1, 4]
    forged["macros"][0]["stream"][-1] = 5
    inconsistent = json.dumps(forged).encode()
    assert project("import_start", revision=9)["offset"] == 0
    for offset in range(0, len(inconsistent), 1024):
        piece = inconsistent[offset:offset + 1024]
        project("import_chunk", revision=9, offset=offset, data=base64.b64encode(piece).decode())
    project("import_finish", "INVALID_PROJECT", revision=9)
    saved = project("read", section="macros", offset=0, limit=1)
    assert saved["revision"] == 9 and saved["items"][0]["actions"] == [{"kind": "tap", "value": 4}]
    assert project("import_start", revision=9)["offset"] == 0
    project("import_chunk", "INVALID_PROJECT", revision=9, offset=1, data="")
    project("import_chunk", "INVALID_PROJECT", revision=9, offset=0, data="!")
    for offset in range(0, len(data), 1024):
        piece = data[offset:offset + 1024]
        assert project("import_chunk", revision=9, offset=offset, data=base64.b64encode(piece).decode())["offset"] == offset + len(piece)
    assert project("import_finish", revision=9)["revision"] == 10
    assert project("undo", revision=10)["revision"] == 11

    # Sixteen slot terminators consume 16 of the 4096 bytes.
    macro = dict(index=0, name="test", description="")
    assert project("set_macro", revision=11, actions=[{"kind": "text", "value": "a" * 4080}], **macro)["revision"] == 12
    assert project("read", section="macros", offset=0, limit=1)["items"][0]["actions"] == [{"kind": "text", "value": "a" * 4080}]
    project("set_macro", "INVALID_PROJECT", revision=12, actions=[{"kind": "text", "value": "a" * 4081}], **macro)
    assert project("undo", revision=12)["revision"] == 13

    # Exercise every newly valid extreme and reject adjacent out-of-range values
    # without consuming the project revision.
    rev = 13
    project("set_qsid", "INVALID_ARGUMENT", revision=rev, namespace="unknown", qsid=2, value=1)
    for setting in BOARD:
        project("set_qsid", "INVALID_PROJECT", revision=rev, qsid=setting, value=1)
    for namespace, rows in [("vial", VIAL), ("ak820", BOARD)]:
        for setting, (low, high, _) in rows.items():
            args = dict(qsid=setting, namespace=namespace)
            project("set_qsid", "INVALID_PROJECT", revision=rev, value=high + 1, **args)
            if low:
                project("set_qsid", "INVALID_PROJECT", revision=rev, value=low - 1, **args)
            if namespace == "ak820" and setting == 24:
                for mask in [3, 5, 31]:
                    project("set_qsid", "INVALID_PROJECT", revision=rev, value=mask, **args)
            for value in (high, low):
                assert project("set_qsid", revision=rev, value=value, **args)["revision"] == rev + 1
                rev += 1
                pages = [project("read", section="settings", offset=o, limit=16) for o in (0, 16)]
                settings = {(s["namespace"], s["qsid"]): s["value"] for p in pages for s in p["items"]}
                assert len(settings) == 30 and settings[namespace, setting] == value
    page = project("read", section="settings", offset=16, limit=16)
    assert page["total"] == 30
    assert {(s["namespace"], s["qsid"]) for s in page["items"] if s["qsid"] in BOARD} == {
        (ns, i) for ns in ("vial", "ak820") for i in BOARD}
    pair = dict(index=7, keycode=4, alt_keycode=5, allowed_mods=1, options=10,
                name="Example", description="Both directions")
    assert project("set_alt_repeat", revision=rev, **pair)["revision"] == rev + 1
    result = project("read", section="alt_repeat", offset=7, limit=1)
    assert result["total"] == 8
    assert result["items"][0] == {k: v for k, v in pair.items() if k != "index"}

    status = project("status")
    assert status["undoDepth"] == 64 and status["redoDepth"] == 0
    revision = status["revision"]
    for step in range(2):
        revision = project("undo", revision=revision)["revision"]
    project("redo", "INVALID_PROJECT", revision=revision - 1)
    assert project("status")["redoDepth"] == 2
    for step in range(2):
        revision = project("redo", revision=revision)["revision"]
    assert project("read", section="alt_repeat", offset=7, limit=1)["items"] == result["items"]

    lighting("read", "INVALID_ARGUMENT", extra=True)
    lighting("unknown", "INVALID_ARGUMENT")
    initial = lighting("read")
    revision = initial["revision"]
    mapping = lighting("mapping")
    assert mapping["led_count"] == 82 and len(mapping["slots"]) == 82 and mapping["encoder_press_has_led"] is False
    lighting("set_colors", "INVALID_LIGHTING", revision=revision, indices=[82], color=[1, 2, 3])
    lighting("set_colors", "INVALID_LIGHTING", revision=revision, indices=[0, 0], color=[1, 2, 3])
    lighting("set_brightness", "INVALID_LIGHTING", revision=revision, brightness=161)
    assert lighting("set_colors", revision=revision, indices=[0, 81], color=[255, 0, 0])["revision"] == revision + 1
    lighting("set_brightness", "INVALID_LIGHTING", revision=revision, brightness=10)
    revision += 1
    frame = lighting("preview", revision=revision, elapsed_ms=0, local_minute=0)["colors"]
    assert len(frame) == 82 and frame[0] == [160, 0, 0] and frame[81] == [160, 0, 0]
    saved = lighting("export")["preset"]
    assert lighting("import", revision=revision, preset=json.dumps(saved))["revision"] == revision + 1
    revision += 1
    assert lighting("preview", revision=revision, elapsed_ms=0, local_minute=0)["colors"] == frame
    palette = lighting("export_palette")["preset"]
    assert lighting("import_palette", revision=revision, preset=json.dumps(palette))["revision"] == revision + 1
    lighting("import", "INVALID_LIGHTING", revision=revision + 1, preset="invalid")

    revision += 1
    assert set(lighting("presets")["presets"]) >= {"game", "aurora", "sunset", "tide", "rain"}

    effects = lighting("builtin_effects")
    assert [entry["effect"] for entry in effects["effects"]] == [0, 1, 2, 6, 13, 14, 31]
    assert effects["max_brightness"] == 160
    mode = dict(effect=31, brightness=160, hue=0, saturation=255, speed=128)
    taps = lighting("preview_builtin", settings=mode, elapsed_ms=256, pressed=[3, 5])
    assert taps["preview"] and taps["colors"][3:6] == [[80, 0, 0], [0, 0, 0], [80, 0, 0]]
    lighting("preview_builtin", "INVALID_LIGHTING", settings=mode, elapsed_ms=0, pressed=[82])
    lighting("preview_builtin", "INVALID_LIGHTING", settings=mode, elapsed_ms=0, pressed=[1, 1])
    lighting("preview_builtin", "INVALID_LIGHTING", settings={**mode, "effect": 1}, elapsed_ms=0)
    lighting("preview_builtin", "INVALID_LIGHTING", settings={**mode, "effect": 99}, elapsed_ms=0)
    assert lighting("read")["revision"] == revision

    def change_light(action, **args):
        nonlocal revision
        result = lighting(action, revision=revision, **args)
        assert result["revision"] == revision + 1
        revision += 1
        return result

    def preview(executable=None):
        return lighting("preview_app", revision=revision, executable=executable, elapsed_ms=730, local_minute=765)

    change_light("set_preset", preset="aurora")
    aurora = preview()["colors"]
    layered = lighting("export")["preset"]
    frame_file = lighting("export_frame", revision=revision, elapsed_ms=730, local_minute=765)
    assert frame_file["revision"] == revision and frame_file["synthetic_inputs"] is False
    assert frame_file["preset"] != lighting("export_palette")["preset"]
    lighting("export_frame", "INVALID_LIGHTING", revision=revision - 1, elapsed_ms=730, local_minute=765)
    change_light("set_colors", indices=[1], color=[255, 0, 0])
    pinned = lighting("export")["preset"]
    assert pinned["base"] == layered["base"] and pinned["layers"][:-1] == layered["layers"]
    assert pinned["layers"][-1]["mask"] == [1]
    painted = preview()["colors"]
    assert painted[1] == [160, 0, 0] and painted[1] != aurora[1]
    assert painted[:1] + painted[2:] == aurora[:1] + aurora[2:]
    lighting("set_colors", "INVALID_LIGHTING", revision=revision, indices=[], color=[0, 0, 0])
    lighting("undo", "INVALID_LIGHTING", revision=revision - 1)
    change_light("undo")
    assert lighting("read")["can_redo"] and preview()["colors"] == aurora
    change_light("redo")
    assert preview()["colors"] == painted
    assert change_light("bind_app", executable="example.exe", preset="game")["index"] == 0
    assert preview("example.exe")["active"] == 0
    game = preview("example.exe")["colors"]
    exact = dict(revision=revision, elapsed_ms=730, local_minute=765)
    assert lighting("preview_app", index=0, **exact)["colors"] == game
    lighting("preview_app", "INVALID_LIGHTING", index=0, executable="example.exe", **exact)
    lighting("preview_app", "INVALID_LIGHTING", index=1, **exact)
    assert game != painted and preview("other.exe")["colors"] == painted
    assert preview()["active"] is None and preview()["colors"] == painted
    change_light("undo")
    assert lighting("apps")["apps"] == [] and preview("example.exe")["colors"] == painted
    change_light("redo")
    assert lighting("apps")["apps"][0]["executable"] == "example.exe"
    assert preview("example.exe")["colors"] == game
    change_light("unbind_app", index=0)
    assert preview("example.exe")["colors"] == painted
    lighting("unbind_app", "INVALID_LIGHTING", revision=revision, index=0)
    change_light("bind_app", executable="custom.exe")
    change_light("set_preset", preset="tide")
    assert preview("custom.exe")["colors"] == painted and preview()["colors"] != painted
    for display in ("spectrum", "pulse", "bass"):
        bars = [55, 180, 90, 255] * 4
        colors = lighting("preview_audio", revision=revision, local_minute=1, display=display,
                          bars=bars, color=[90, 255, 33])["colors"]
        assert len(colors) == 82 and max(map(max, colors)) <= 160
        for colors in ["aurora", "ice", "fire", "solid"]:
            levels = lighting("preview_audio", revision=revision, local_minute=1, display=display,
                              bars=[255] * 16, color=[90, 255, 33], colors=colors)["colors"]
            assert len(levels) == 82 and max(map(max, levels)) <= 160
            assert levels[0] != [0, 0, 0]
    lighting("preview_open_rgb", "INVALID_LIGHTING", revision=revision, local_minute=0, colors=[[255, 255, 255]])
    assert lighting("preview_open_rgb", revision=revision, local_minute=0,
                    colors=[[255, 0, 0]] * 82)["colors"] == [[160, 0, 0]] * 82

    prefs = _call(client, "ak820_preferences", {"action": "read"})
    focus = _call(client, "ak820_preferences", {"action": "gnome_focus"})
    assert not focus["active"] and not focus["enabled"]
    _call(client, "ak820_preferences", {"action": "install_gnome_focus", "revision": prefs["revision"],
                                        "confirm_session_window_details": True}, "authorization_denied")
    assert _call(client, "ak820_preferences", {"action": "gnome_focus"}) == focus
    _call(client, "ak820_preferences", {"action": "set", "revision": prefs["revision"], "theme": "dark"}, "authorization_denied")
    _call(client, "ak820_preferences", {"action": "read", "extra": True}, "INVALID_ARGUMENT")
    assert _call(client, "ak820_preferences", {"action": "read"}) == prefs
    lighting("save_desktop", "authorization_denied", revision=revision, preferences_revision=prefs["revision"])
    lighting("discover_apps", "authorization_denied", revision=revision, opt_in=True)
    lighting("bind_discovered_app", "authorization_denied", revision=revision, selection="x" * 32)
    lighting("save_app", "authorization_denied", revision=revision, index=0, preferences_revision=prefs["revision"])
    saved = lighting("load_desktop", revision=revision)
    assert saved["app_count"] == 0 and saved["preferences_revision"] == prefs["revision"]
    assert _call(client,"ak820_preferences",{"action":"read"}) == prefs


def exercise_control_preferences(client):
    def prefs(action, error=None, **args):
        return _call(client, "ak820_preferences", {"action": action, **args}, error)

    old = prefs("read")
    assert prefs("input_language") == {"language": "en", "available": True, "enabled": False,
                                      "mode": "normal", "synthetic": True,
                                      "sync_caps_word": False, "sync_caps_word_supported": old["sync_caps_word_supported"]}
    assert old["sync_caps_word"] is False
    prefs("input_language", "INVALID_ARGUMENT", title=True)
    revision = old["revision"]
    focus = prefs("gnome_focus")
    assert focus == {"supported": True, "enabled": False, "active": False,
                     "restart_required": False, "synthetic": True,
                     "includes_background_windows": True,
                     "shares_on_session_bus": ["window_titles", "application_ids", "process_ids"]}
    prefs("gnome_focus", "INVALID_ARGUMENT", title=True)
    prefs("install_gnome_focus", "INVALID_ARGUMENT", revision=revision)
    prefs("install_gnome_focus", "INVALID_ARGUMENT", revision=revision,
          confirm_session_window_details=True, path="/rejected")
    prefs("install_gnome_focus", "PREFERENCES_UNAVAILABLE", revision=revision,
          confirm_session_window_details=False)
    prefs("install_gnome_focus", "PREFERENCES_UNAVAILABLE", revision="obsolete",
          confirm_session_window_details=True)
    assert prefs("gnome_focus") == focus
    enabled = prefs("install_gnome_focus", revision=revision, confirm_session_window_details=True)
    assert enabled == {**focus, "enabled": True, "active": True}
    assert prefs("gnome_focus") == enabled
    assert prefs("read") == old
    for scale in (0.4, 2.1, 1.05):
        prefs("set", "PREFERENCES_UNAVAILABLE", revision=revision, ui_scale=scale)
    prefs("set", "PREFERENCES_UNAVAILABLE", revision=revision)
    prefs("set", "INVALID_ARGUMENT", revision=revision, language="unknown")
    assert old["theme"] == "system"
    prefs("set", "INVALID_ARGUMENT", revision=revision, theme="unknown")
    prefs("set", "INVALID_ARGUMENT", revision=revision, accent="silver")
    prefs("set", "INVALID_ARGUMENT", revision=revision, key_legend_layout={"layout": "ru", "order": "left"})
    prefs("set", "PREFERENCES_UNAVAILABLE", revision=revision,
          key_legend_layout={"layout": "en", "order": "secondary_first"})
    toggles = ("show_made_by_signature", "show_shifted_number_symbols", "layer_hover_preview",
               "encoder_hover_enlarge", "middle_click_assigns_transparent", "guided_settings_enabled",
               "reduce_guided_motion", "diagnostics_enabled")
    options = {name: not old[name] for name in toggles}
    options.update(accent="teal", key_legend_layout={"layout": "ru-engineering", "order": "secondary_first"})
    changed = prefs("set", revision=revision, theme="dark", language="russian", ui_scale=1.2, **options,
                    close_to_tray_behavior="close", indicator_enabled=True, indicator_english="on", indicator_russian="off")
    assert changed["revision"] != revision and changed["theme"] == "dark"
    assert all(changed[key] == expected for key, expected in options.items())
    assert changed["language"] == "russian" and abs(changed["ui_scale"] - 1.2) < 0.0001
    assert changed["close_to_tray_behavior"] == "close"
    assert changed["indicator"] == {"enabled": True, "english": "on", "russian": "off"}
    prefs("set", "PREFERENCES_UNAVAILABLE", revision=revision, theme=old["theme"])
    assert prefs("read") == changed

    def lighting(action, error=None, **args):
        return _call(client, "ak820_lighting", {"action": action, **args}, error)

    loaded = lighting("load_desktop", revision=0)
    assert loaded["preferences_revision"] == changed["revision"] and loaded["revision"] == 1
    assert lighting("set_preset", revision=1, preset="sunset")["revision"] == 2
    assert lighting("bind_app", revision=2, executable="demo.exe", preset="game")["revision"] == 3
    music = dict(colors="fire", display="bass", smoothing=63, automatic_gain=True, sensitivity=110)
    lighting("save_desktop","INVALID_LIGHTING",revision=2,preferences_revision=changed["revision"])
    lighting("save_desktop","INVALID_LIGHTING",revision=3,preferences_revision=revision)
    lighting("save_desktop","INVALID_LIGHTING",revision=3,preferences_revision=changed["revision"],
             music={**music, "smoothing": 110})
    assert prefs("read") == changed
    saved = lighting("save_desktop", revision=3, preferences_revision=changed["revision"], music=music)
    current = prefs("read")
    assert current == {**changed, "revision": saved["preferences_revision"]}
    assert current != changed and saved["saved"]
    scene = lighting("read")["preset"]
    assert lighting("set_preset", revision=3, preset="aurora")["revision"] == 4
    lighting("save_desktop","INVALID_LIGHTING", revision=4, preferences_revision=changed["revision"])
    assert lighting("unbind_app", revision=4, index=0)["revision"] == 5
    loaded = lighting("load_desktop", revision=5)
    assert loaded["revision"] == 6 and loaded["app_count"] == 1
    assert all(loaded["music"][k] == v for k,v in music.items())
    assert lighting("read")["preset"] == scene
    assert lighting("preview_app", revision=6, executable="demo.exe", elapsed_ms=81, local_minute=542)["active"] == 0
    assert lighting("undo", revision=6)["revision"] == 7
    assert lighting("apps")["apps"] == [] and prefs("read") == current
    lighting("load_app", "INVALID_LIGHTING", revision=6, index=0)
    lighting("load_app", "INVALID_LIGHTING", revision=7, index=99)
    loaded_app = lighting("load_app", revision=7, index=0)
    assert loaded_app["revision"] == 8 and loaded_app["preferences_revision"] == current["revision"]
    app_scene = lighting("export")["preset"]
    assert app_scene != scene
    assert lighting("set_brightness", revision=8, brightness=28)["revision"] == 9
    lighting("save_app", "INVALID_LIGHTING", revision=8, index=0, preferences_revision=current["revision"])
    lighting("save_app", "INVALID_LIGHTING", revision=9, index=0, preferences_revision="stale")
    lighting("save_app", "INVALID_LIGHTING", revision=9, index=1, preferences_revision=current["revision"])
    lighting("save_desktop", "INVALID_LIGHTING", revision=9, preferences_revision=current["revision"])
    after = lighting("export")["preset"]
    assert after != app_scene
    saved_app = lighting("save_app", revision=9, index=0, preferences_revision=current["revision"])
    assert saved_app["saved"] and saved_app["preferences_revision"] != current["revision"]
    assert lighting("apps")["apps"] == [{"index": 0, "executable": "demo.exe", "preset": None}]
    loaded = lighting("load_desktop", revision=9)
    assert loaded["app_count"] == 1 and all(loaded["music"][k] == v for k, v in music.items())
    assert lighting("read")["preset"] == scene
    assert lighting("load_app", revision=10, index=0)["revision"] == 11
    assert lighting("export")["preset"] == after
    assert lighting("load_desktop", revision=11)["revision"] == 12
    lighting("discover_apps", "INVALID_ARGUMENT", revision=12)
    lighting("discover_apps", "INVALID_LIGHTING", revision=12, opt_in=False)
    discovered = lighting("discover_apps", revision=12, opt_in=True)
    assert discovered["expires_in_seconds"] == 60 and discovered["apps"] == []
    lighting("bind_discovered_app", "INVALID_LIGHTING", revision=12, selection="f" * 32)
    lighting("bind_discovered_app", "INVALID_ARGUMENT", revision=12, selection="f" * 32, path="/rejected")
    assert lighting("read")["preset"] == scene
