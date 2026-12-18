@echo off
rem Gets the newest Specter for Garry's Mod, with its showcase map, Specter glass and Specter together, and puts them
rem into Garry's Mod. The Specter that is there now is kept aside. Close Garry's Mod first.
powershell -NoProfile -ExecutionPolicy Bypass -Command "[Net.ServicePointManager]::SecurityProtocol = 'Tls12'; iex (Invoke-RestMethod 'https://raw.githubusercontent.com/worldshapergame/specter/main/tools/friend/get_specter.ps1')"
