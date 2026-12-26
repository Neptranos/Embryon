@echo off
rem Double-clic : tests exigeants d'Embryon (pieges, journee complete, intelligence).
rem Relancable : l'examen reprend ou il s'etait arrete. Ferme d'abord la fenetre d'Embryon.
rem Autres essais : EPREUVES.cmd duel A.gguf B.gguf  /  EPREUVES.cmd endurance --heures 6
chcp 65001 >nul
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\windows\epreuves.ps1" %*
echo.
pause
