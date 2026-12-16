@echo off
rem Double-clic : test prioritaire de la phase 1 (LoRA en Vulkan) puis mesure de vitesse.
chcp 65001 >nul
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\windows\tester.ps1" %*
echo.
pause
