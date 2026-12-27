@echo off
rem Kaynaktan derler ve kurar / Builds from source and installs. Ayrinti / Details: README.md, README.en.md
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\kaynaktan-kur.ps1" %*
set KOD=%ERRORLEVEL%
echo.
pause
exit /b %KOD%
