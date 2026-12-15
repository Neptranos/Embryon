@echo off
rem Double-clic : installe tout ce qu'il faut pour Embryon (prérequis, outils, modèles, compilation).
rem Relançable sans risque : ce qui est déjà fait est sauté.
chcp 65001 >nul
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\windows\installer.ps1" %*
echo.
pause
