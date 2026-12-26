@echo off
cd /d "%~dp0"
start "" cmd /c "timeout /t 2 >nul & start http://localhost:8765/manabi-de-praxis.html"
py -m http.server 8765 --bind 127.0.0.1 || python -m http.server 8765 --bind 127.0.0.1
pause
