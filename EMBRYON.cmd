@echo off
rem Double-clic : ouvre la fenêtre de discussion d'Embryon.
if not exist "%~dp0target\release\embryon-fenetre.exe" (
  echo Embryon n'est pas encore installe : lance d'abord INSTALLER.cmd.
  pause
  exit /b 1
)
start "" "%~dp0target\release\embryon-fenetre.exe"
