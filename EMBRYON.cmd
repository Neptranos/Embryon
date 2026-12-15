@echo off
rem Double-clic : ouvre la fenêtre de discussion d'Embryon.
if not exist "%~dp0target\release\embryon-fenetre.exe" (
  echo Embryon n'est pas encore installe : lance d'abord INSTALLER.cmd.
  pause
  exit /b 1
)
rem Rafraichit les listes des Shields si elles ont plus de 3 jours (sans bloquer si hors ligne).
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\windows\filtres.ps1"
start "" "%~dp0target\release\embryon-fenetre.exe"
