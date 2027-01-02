Scour @VERSION@ — Windows, EXPERIMENTAL
===========================================

The Windows build of a file search tool used daily on Linux. It has been run
on a few Windows machines; it is not tested the way the Linux build is.

No administrator needed, no Visual C++ Redistributable (statically linked).

INSTALL
-------
Double-click install.cmd. It copies Scour to %LOCALAPPDATA%\Programs\Scour,
adds Scour to the Start menu and that folder to your PATH, and opens the
window. The window asks once whether to start Scour with Windows; yes keeps
the index current between windows, and opens nothing at login.

Every fixed drive is indexed — C:, D: and the rest; USB sticks, DVDs and
network drives are not. The first scan walks each drive, so it takes a while.

Settings has a switch that runs Scour as a Windows service instead. It asks
for an administrator once; from then on an NTFS drive is read from its file
table in seconds, and followed through its change journal.

Without installing: run scour-gui.exe from this folder. It starts the service
itself.

SETTINGS
--------
%APPDATA%\scour\config\config.toml, written on the first start. To index
other folders, list them as [[source]] entries: config-example.toml shows how.
A source listed there replaces the drives, so list everything you want.
Restart the service afterwards: close Scour, end scourd.exe in Task Manager,
open Scour again.

OTHER FACES
-----------
   scour            the command line:  scour report   scour *.pdf
   scour-tui        full-screen terminal
   scour-web        in the browser
   scour-mcp        MCP server, for AI tools
   scour-extractor  reads PDF and old Office files for the service; not run by hand

REMOVE
------
Run uninstall.cmd in %LOCALAPPDATA%\Programs\Scour. The index and settings
stay in %LOCALAPPDATA%\scour and %APPDATA%\scour; delete those as well for a
clean slate.

Untried on Windows: FAT32 volumes.

Licence: MIT or Apache-2.0, both files beside this.
