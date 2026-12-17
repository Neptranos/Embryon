@echo off
rem Double-clic : ouvre la fenêtre de discussion d'Embryon.
if not exist "%~dp0target\release\embryon-fenetre.exe" (
  echo Embryon n'est pas encore installe : lance d'abord INSTALLER.cmd.
  pause
  exit /b 1
)
rem Mode portable : si le dossier "donnees" existe, tout Embryon reste dans ce dossier.
if exist "%~dp0donnees\" (
  set "EMBRYON_HOME=%~dp0donnees"
  set "PATH=%~dp0donnees\outils\ffmpeg\bin;%PATH%"
)
rem DLL de la voix a cote de l'executable, listes des Shields rafraichies (sans bloquer si hors ligne).
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\windows\fenetre.ps1"
start "" "%~dp0target\release\embryon-fenetre.exe"
