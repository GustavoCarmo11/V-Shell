"""Run with python3 scripts/test_integrations.py. Never writes to the real home."""

import json
import os
from pathlib import Path
import runpy
import tempfile
import unittest
from unittest.mock import patch


SCRIPTS = Path(__file__).resolve().parent
scheme = runpy.run_path(str(SCRIPTS / "v-shell-apply-scheme"))
profile = runpy.run_path(str(SCRIPTS / "v-shell-profile-photo"))


class Integrations(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.home = Path(temp.name)
        env = patch.dict(os.environ, HOME=temp.name, XDG_DATA_HOME=str(self.home / "data"),
                         XDG_DATA_DIRS=str(self.home / "system-data"))
        env.start()
        self.addCleanup(env.stop)

    def test_photo_is_replaced_only_after_valid_decode(self):
        from PIL import Image

        photo = self.home / "foto de verão.jpg"
        face = self.home / ".face"
        icon = self.home / ".face.icon"
        icon.symlink_to(".face")
        Image.new("RGB", (1200, 900), "green").save(photo)
        profile["apply_photo"](photo)
        with Image.open(icon) as saved:
            self.assertEqual(saved.format, "PNG")
            self.assertEqual(saved.size, (768, 768))
        original = face.read_bytes()
        photo.write_bytes(b"invalid")
        with self.assertRaises(OSError):
            profile["apply_photo"](photo)
        self.assertEqual(original, face.read_bytes())

    def test_thunar_uses_a_local_file_argument(self):
        profile["install_action"]()
        entry = self.home / "data/Thunar/sendto/v-shell-profile-photo.desktop"
        self.assertIn(' --set %f\n', entry.read_text())

    def test_switching_mode_updates_gtk_colours_and_preserves_manual_themes(self):
        config = self.home / "config"
        state = self.home / "state/v-shell"
        state.mkdir(parents=True)
        colours = dict.fromkeys(scheme["STARSHIP_ROLES"].values(), "#123456")
        original = {}
        for version in (3, 4):
            directory = config / f"gtk-{version}.0"
            directory.mkdir(parents=True)
            (directory / "settings.ini").write_text(
                "[Settings]\ngtk-theme-name=MeuTema\ngtk-icon-theme-name=Papirus\n"
            )
            original[directory / "gtk.css"] = '@import "thunar.css";\n'
        for tool in ("qt5ct", "qt6ct"):
            (config / tool).mkdir()
            original[config / tool / f"{tool}.conf"] = (
                "[Appearance]\ncustom_palette=true\ncolor_scheme_path=/meu/tema.conf\n"
            )
        for path, text in original.items():
            path.write_text(text)

        env = dict(XDG_CONFIG_HOME=str(config), XDG_STATE_HOME=str(state.parent),
                   HYPRLAND_INSTANCE_SIGNATURE="test", DBUS_SESSION_BUS_ADDRESS="test")
        with patch.dict(os.environ, env), patch("shutil.which", return_value="test"), \
                patch("subprocess.run") as commands:
            commands.return_value.stdout = "'Papirus'\n"
            for mode in ("light", "dark", "light"):
                commands.reset_mock()
                colours["primary"] = "#abcdef" if mode == "light" else "#123456"
                colours["primary_container"] = "#dbe8ff"
                colours["on_primary_container"] = "#131c33"
                (state / "scheme.json").write_text(json.dumps(
                    {"version": 1, "mode": mode, "colours": colours}
                ))
                self.assertEqual(scheme["apply"](), 0)
                for version in (3, 4):
                    text = (config / f"gtk-{version}.0/settings.ini").read_text()
                    self.assertEqual(text.count("gtk-application-prefer-dark-theme="), 1)
                    self.assertIn(f"gtk-application-prefer-dark-theme={int(mode == 'dark')}", text)
                    self.assertIn("gtk-theme-name=MeuTema\n", text)
                    self.assertIn("gtk-icon-theme-name=Papirus\n", text)
                for path, text in original.items():
                    current = path.read_text()
                    if path.name == "gtk.css":
                        block = scheme["GTK_PALETTE_BLOCK"]
                        self.assertEqual(len(block.findall(current)), 1)
                        self.assertEqual(block.sub("", current), text)
                        self.assertIn(f'@define-color accent_color {colours["primary"]};', current)
                        self.assertEqual(":root {" in current, path.parent.name == "gtk-4.0")
                        self.assertIn(".thunar .sidebar .view:selected", current)
                        self.assertIn(".thunar .frame.standard-view .view.cell:hover", current)
                        self.assertIn("@define-color v_shell_thunar_hover_bg #dbe8ff;", current)
                        self.assertIn("@define-color v_shell_thunar_hover_fg #131c33;", current)
                    else:
                        self.assertEqual(current, text)
                calls = [call.args[0] for call in commands.call_args_list]
                self.assertIn(("gsettings", "set", "org.gnome.desktop.interface",
                               "color-scheme", f"prefer-{mode}"), calls)
                self.assertNotIn("QT_QPA_PLATFORMTHEME", str(calls))
                self.assertFalse(any("gtk-theme" in args for args in calls))

    def test_papirus_variant_inherits_the_original_and_switches_folder_presets(self):
        system_icons = self.home / "system-data/icons"
        data = self.home / "data"
        relative = Path("48x48/places")
        for theme in ("Papirus", "Papirus-Light", "Papirus-Dark"):
            parent = system_icons / theme
            places = parent / relative
            places.mkdir(parents=True)
            (parent / "index.theme").write_text(
                f"[Icon Theme]\nName={theme}\nInherits=hicolor\nDirectories=48x48/places\n"
                "\n[48x48/places]\nSize=48\nContext=Places\n"
            )
            for colour in ("pink", "cyan"):
                for name in (f"folder-{colour}.svg", f"user-{colour}-desktop.svg"):
                    (places / name).write_text("<svg/>")
            (places / "folder.svg").symlink_to("folder-cyan.svg")
        manual = data / "icons/Papirus-Dark"
        manual.mkdir(parents=True)
        (manual / "index.theme").write_text("custom")

        variant = data / "icons/V-Shell-Papirus-Light"
        link = variant / relative / "folder.svg"
        for accent, colour in (("#ffb5d0", "pink"), ("#a4cce4", "cyan")):
            self.assertEqual(scheme["sync_papirus_folders"](
                data, [system_icons], "Papirus-Light", accent), variant.name)
            self.assertEqual(link.readlink().name, f"folder-{colour}.svg")
            self.assertEqual(link.with_name("user-desktop.svg").readlink().name,
                             f"user-{colour}-desktop.svg")
        self.assertEqual((system_icons / "Papirus-Light" / relative / "folder.svg").readlink(),
                         Path("folder-cyan.svg"))
        self.assertIn("\nInherits=Papirus-Light\n", (variant / "index.theme").read_text())
        self.assertFalse((data / "icons/Papirus-Light").exists())
        self.assertEqual(list(manual.iterdir()), [manual / "index.theme"])

    def test_legacy_cleanup_retires_generated_links_and_preserves_user_assets(self):
        data = self.home / "data"
        theme = data / "icons/Papirus-Light"
        source = self.home / "system-data/icons/Papirus-Light"
        relative = Path("48x48/places")
        places = theme / relative
        places.mkdir(parents=True)
        (theme / ".v-shell-folders").write_text(f"{source}\npink\n")
        (places / "folder.svg").symlink_to(source / relative / "folder-pink.svg")
        (places / "user-desktop.svg").symlink_to(source / relative / "user-cyan-desktop.svg")
        (places / "custom.svg").write_text("<svg/>")
        (places / "folder-private.svg").symlink_to("/my/icons/private.svg")

        scheme["retire_legacy_papirus_overlays"](data)
        self.assertEqual({path.name for path in places.iterdir()},
                         {"custom.svg", "folder-private.svg"})
        self.assertFalse((theme / ".v-shell-folders").exists())

    def test_release_respects_caelestia_theme_changes(self):
        env = {"DBUS_SESSION_BUS_ADDRESS": "test"}
        with patch.dict(os.environ, env), patch("shutil.which", return_value="gsettings"), \
                patch("subprocess.run") as commands:
            commands.return_value.stdout = "'V-Shell-Papirus-Light'\n"
            self.assertTrue(scheme["release_icon_theme"](self.home / "data"))
            commands.assert_called_with(
                ("gsettings", "set", *scheme["ICON_SETTINGS"], "Papirus-Light"),
                check=True, timeout=3,
            )
            commands.reset_mock()
            commands.return_value.stdout = "'Papirus-Dark'\n"
            self.assertTrue(scheme["release_icon_theme"](self.home / "data"))
            commands.assert_called_once_with(
                ("gsettings", "get", *scheme["ICON_SETTINGS"]),
                capture_output=True, text=True, check=True, timeout=3,
            )


if __name__ == "__main__":
    unittest.main()
