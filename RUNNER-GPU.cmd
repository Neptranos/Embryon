@echo off
rem Double-clic : ce PC exécute automatiquement les tests GPU d'Embryon envoyés par GitHub.
rem Pour le retirer : RUNNER-GPU.cmd -Desinstaller
chcp 65001 >nul
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\windows\runner-gpu.ps1" %*
echo.
pause
