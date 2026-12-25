@echo off
rem Double-clic : conversation vocale avec Embryon ("Reveille-toi Embryon").
rem Premier lancement : telechargement des modeles vocaux, puis enregistrement de ta voix.
chcp 65001 >nul
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\windows\voix.ps1" %*
echo.
pause
