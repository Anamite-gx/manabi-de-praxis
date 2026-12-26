"""Run from the repository root before `cargo build`: writes the script hash and the source archive."""
import base64, hashlib, re, subprocess
html = open("assets/index.html", encoding="utf-8").read()
script = re.search(r"<script>(.*?)</script>", html, re.S)[1].replace("\r\n", "\n")
open("assets/script.sha", "w", newline="").write("sha256-" + base64.b64encode(hashlib.sha256(script.encode()).digest()).decode())
subprocess.run(["git", "archive", "--format=zip", "-o", "assets/source.zip", "HEAD"], check=True)
