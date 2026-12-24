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
        env = patch.dict(os.environ, HOME=temp.name, XDG_DATA_HOME=str(self.home / "data"))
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

    def test_switching_mode_preserves_manual_themes(self):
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
            for mode in ("light", "dark", "light"):
                commands.reset_mock()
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
                    self.assertEqual(path.read_text(), text)
                calls = [call.args[0] for call in commands.call_args_list]
                self.assertIn(("gsettings", "set", "org.gnome.desktop.interface",
                               "color-scheme", f"prefer-{mode}"), calls)
                self.assertNotIn("QT_QPA_PLATFORMTHEME", str(calls))
                self.assertFalse(any("gtk-theme" in args for args in calls))


if __name__ == "__main__":
    unittest.main()
