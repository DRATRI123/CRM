@echo off
rem ===========================================================================
rem  Ledger CRM - install and run everything on Windows WITHOUT Docker.
rem
rem    run-crm-local.bat          install what is missing, start, open browser
rem    run-crm-local.bat stop     stop everything (your data is kept)
rem    run-crm-local.bat status   show what is running
rem    run-crm-local.bat logs     open the folder with the log files
rem    run-crm-local.bat update   get the latest code (git pull) and app, restart
rem    run-crm-local.bat reset    DELETE all data and secrets, start from nothing
rem    run-crm-local.bat email    set up sending email (Gmail or any provider)
rem
rem  The first run downloads ONE ready-made package (about 150 MB) that GitHub
rem  builds from this project: the API and web app plus Node.js, Python with
rem  the AI service installed, PostgreSQL 16 and the C++ runtime, all into
rem  .local. Nothing is installed into Windows and nothing asks permission.
rem  After the download, the first start takes a minute or two; later starts
rem  take seconds. If that package cannot be downloaded, each tool is fetched
rem  from its publisher instead (no winget, no Docker). If the ready-made app
rem  cannot be downloaded either, it builds from the
rem  source code, which needs Rust and the Microsoft C++ build tools (installed
rem  too; Windows asks first) and 20-40 minutes. To always build from source:
rem    set CRM_BUILD_FROM_SOURCE=1
rem
rem  Everything this file creates stays in the .local folder next to it: the
rem  database (its own PostgreSQL on port 5433), uploaded files, settings with
rem  generated secrets, and logs. Everything listens on this computer only.
rem ===========================================================================
setlocal EnableExtensions DisableDelayedExpansion
cd /d "%~dp0"
set "ROOT=%~dp0"
set "LOCAL=%ROOT%.local"
set "LOGS=%LOCAL%\logs"
set "PGDATA=%LOCAL%\pgdata"
set "SETTINGS=%LOCAL%\settings.env"
set "VENV=%LOCAL%\pyenv"
set "AI_PY=%LOCAL%\pyenv\Scripts\python.exe"
if exist "%LOCAL%\tools\python\crm-ai.txt" set "AI_PY=%LOCAL%\tools\python\python.exe"
set "PGPORT=5433"
set "APP=%LOCAL%\app"
set "API_EXE=%ROOT%backend\target\release\crm-api.exe"
set "WEB_DIR=%ROOT%frontend\.next\standalone"
rem The ready-made build, once downloaded, is used in their place.
if exist "%APP%\crm-api.exe" set "API_EXE=%APP%\crm-api.exe"
if exist "%APP%\standalone\server.js" set "WEB_DIR=%APP%\standalone"
rem Where the ready-made Windows build is published (change it for a fork).
if not defined CRM_BUNDLE_REPO set "CRM_BUNDLE_REPO=dratri123/crm"
set "BUNDLE_URL=https://github.com/%CRM_BUNDLE_REPO%/releases/download/windows-latest"
set "TOOLS=%LOCAL%\tools"
set "DL=%LOCAL%\downloads"
set "VSWHERE=%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe"
rem Versions downloaded when missing (Node.js is always the latest 22.x).
set "PG_VERSION=16.6-1"
set "PY_VERSION=3.13.17"
rem Tools set up by this file, or installed during this run, are not on PATH yet.
set "PATH=%TOOLS%\node;%USERPROFILE%\.cargo\bin;%ProgramFiles%\nodejs;%PATH%"

if not exist "%ROOT%backend\Cargo.toml" (
  echo This file must stay in the main folder of the CRM project.
  goto :fail
)

set "ACTION=%~1"
if "%ACTION%"=="" set "ACTION=start"
rem Internal: each service runs in its own window through these.
if /i "%ACTION%"=="__api" goto :svc_api
if /i "%ACTION%"=="__web" goto :svc_web
if /i "%ACTION%"=="__ai"  goto :svc_ai
if /i "%ACTION%"=="__db"  goto :svc_db
title Ledger CRM

if /i "%ACTION%"=="start"  goto :start
if /i "%ACTION%"=="stop"   goto :stop
if /i "%ACTION%"=="status" goto :status
if /i "%ACTION%"=="logs"   goto :logs
if /i "%ACTION%"=="update" goto :update
if /i "%ACTION%"=="reset"  goto :reset
if /i "%ACTION%"=="email"  goto :email
echo Unknown command "%ACTION%".
echo Use: run-crm-local.bat [start ^| stop ^| status ^| logs ^| update ^| reset ^| email]
exit /b 1

rem ===========================================================================
:start
if not exist "%LOGS%" mkdir "%LOGS%"
echo [1/6] Checking the tools...
call :get_full
call :need_postgres
if errorlevel 1 goto :fail
call :need_node
if errorlevel 1 goto :fail
call :need_python
if errorlevel 1 goto :fail

echo [2/6] Settings...
call :ensure_settings
if errorlevel 1 goto :fail
call :load_settings

call :stop_services
echo [3/6] Database...
call :start_db
if errorlevel 1 goto :fail

echo [4/6] Getting the app ready...
call :build
if errorlevel 1 goto :fail

echo [5/6] Starting the services...
call :api_env
call :migrate
if errorlevel 1 goto :fail
start "CRM API" /min cmd /c ""%~f0" __api"
start "CRM AI" /min cmd /c ""%~f0" __ai"
start "CRM Web" /min cmd /c ""%~f0" __web"

echo [6/6] Waiting for the app to answer...
call :wait_web
if errorlevel 1 goto :not_ready
echo.
echo ===========================================================================
echo  Ledger CRM is running.
echo.
echo    App:   http://localhost:3000   (create your account and company there)
echo    API:   http://localhost:8080
echo.
echo  The services run in minimized windows named "CRM ...". Closing this
echo  window does not stop them; run-crm-local.bat stop does.
echo  Logs: .local\logs
echo ===========================================================================
start "" "http://localhost:3000"
goto :done

rem ===========================================================================
:stop
call :stop_services
call :find_pg
if not errorlevel 1 if exist "%PGDATA%\PG_VERSION" "%PGBIN%\pg_ctl.exe" stop -D "%PGDATA%" -m fast >nul 2>nul
echo Stopped. Your data is kept; run-crm-local.bat starts it again.
goto :done

:status
powershell -NoProfile -ExecutionPolicy Bypass -Command "$r=$env:ROOT.TrimEnd('\'); $cl=@(Get-CimInstance Win32_Process | ForEach-Object { [string]$_.CommandLine } | Where-Object { $_.IndexOf($r, [StringComparison]::OrdinalIgnoreCase) -ge 0 }); foreach($s in @(@('API','crm-api\.exe'), @('Web','standalone\\server\.js'), @('AI','pyenv|tools\\python\\python\.exe'))){ $on=@($cl | Where-Object { $_ -match $s[1] }).Count -gt 0; Write-Host (($s[0]+':').PadRight(11) + $(if($on){'running'}else{'stopped'})) }"
call :find_pg
if errorlevel 1 goto :done
"%PGBIN%\pg_ctl.exe" status -D "%PGDATA%" >nul 2>nul && (echo Database:  running) || (echo Database:  stopped)
goto :done

:logs
if not exist "%LOGS%" mkdir "%LOGS%"
start "" explorer "%LOGS%"
exit /b 0

:update
where git >nul 2>nul
if errorlevel 1 (
  echo Git is not installed, so the code cannot be updated automatically.
  echo Install it from https://git-scm.com/download/win and run this file again.
  goto :fail
)
echo Getting the latest code...
git pull --ff-only
if errorlevel 1 (
  echo Could not update the code. If you changed files yourself, keep a copy and try again.
  goto :fail
)
set "FORCE_BUILD=1"
goto :start

:email
if not exist "%SETTINGS%" (
  echo Run run-crm-local.bat once first, then set up email.
  goto :fail
)
echo.
echo  Email setup. Password resets, team invitations, reminders and approvals
echo  are sent from this address. Any email account works.
echo.
set "EM_FILE=%SETTINGS%"
set "EM_OUT=%LOCAL%\email-address.txt"
powershell -NoProfile -ExecutionPolicy Bypass -Command "$ErrorActionPreference='Stop'; $addr=([string](Read-Host 'Email address the CRM sends from, e.g. clinic@gmail.com')).Trim(); if($addr -notmatch '^[^@\s<>]+@[^@\s<>]+\.[^@\s<>]+$'){ Write-Host 'That is not an email address.'; exit 1 }; $dom=$addr.Split('@')[1].ToLower(); $known=@{ 'gmail.com'='smtp.gmail.com'; 'googlemail.com'='smtp.gmail.com'; 'yahoo.com'='smtp.mail.yahoo.com'; 'yahoo.co.in'='smtp.mail.yahoo.com'; 'zoho.com'='smtp.zoho.com'; 'zohomail.com'='smtp.zoho.com'; 'zoho.in'='smtp.zoho.in'; 'zohomail.in'='smtp.zoho.in' }; $h=$known[$dom]; $port=465; if($h){ Write-Host ('  Mail server: '+$h+', port 465') } else { Write-Host '  Your email provider tells you its SMTP server, often in its help pages or admin panel.'; $h=([string](Read-Host 'SMTP server, e.g. smtp.yourdomain.com')).Trim(); if($h -notmatch '^[A-Za-z0-9.-]+$'){ Write-Host 'That is not a server name.'; exit 1 }; $p=([string](Read-Host 'Port: 465 or 587 [465]')).Trim(); if($p){ $port=[int]$p } }; $gmail=$h -eq 'smtp.gmail.com'; if($gmail){ Write-Host '  Gmail needs an App Password, not your normal password:'; Write-Host '  turn on 2-Step Verification, then create one at https://myaccount.google.com/apppasswords' } elseif($known[$dom]){ Write-Host '  Use an app password from your email account security settings.' }; $user=([string](Read-Host ('Login name ['+$addr+']'))).Trim(); if(-not $user){ $user=$addr }; $sec=Read-Host 'Password - not shown while you type' -AsSecureString; $pw=[Runtime.InteropServices.Marshal]::PtrToStringBSTR([Runtime.InteropServices.Marshal]::SecureStringToBSTR($sec)); if($gmail){ $pw=$pw -replace '\s','' }; if(-not $pw){ Write-Host 'No password given.'; exit 1 }; $name=([string](Read-Host 'Sender name people see [Ledger CRM]')) -replace '[<>,;:\\\[\]()@#$]',''; $name=$name.Trim(); if(-not $name){ $name='Ledger CRM' }; $cred=[Uri]::EscapeDataString($user)+':'+[Uri]::EscapeDataString($pw)+'@'+$h; if($port -eq 465){ $url='smtps://'+$cred+':465' } else { $url='smtp://'+$cred+':'+$port+'?tls=required' }; $f=$env:EM_FILE; $lines=@(); if(Test-Path -LiteralPath $f){ $lines=@(Get-Content -LiteralPath $f | Where-Object { $_ -notmatch '^(SMTP_URL|MAIL_FROM)=' }) }; $lines+=('SMTP_URL='+$url); $lines+=('MAIL_FROM='+$name+' <'+$addr+'>'); [IO.File]::WriteAllText($f, (($lines -join [char]10)+[char]10), (New-Object Text.UTF8Encoding $false)); [IO.File]::WriteAllText($env:EM_OUT, $addr); Write-Host '  Saved.'"
if errorlevel 1 goto :fail
set "TEST_TO="
set /p TEST_TO=<"%EM_OUT%"
del /q "%EM_OUT%" >nul 2>nul
call :load_settings
call :api_env
echo   Sending a test email to %TEST_TO%...
"%API_EXE%" mail-test "%TEST_TO%" > "%LOGS%\mail-test.log" 2>&1
if errorlevel 1 goto :email_failed
echo   Test email sent. Look in the inbox, and the spam folder, of %TEST_TO%.
echo   Restarting the CRM so it uses this email...
goto :start
:email_failed
type "%LOGS%\mail-test.log"
findstr /c:"unknown command" "%LOGS%\mail-test.log" >nul && echo Run run-crm-local.bat update first: this version cannot send a test email yet.
echo.
echo The test email could not be sent; the settings are saved anyway.
echo  - Gmail, Yahoo, Zoho: use an App Password, not your normal password.
echo  - Check the server name and port with your email provider.
echo Run %~nx0 email again to change them.
goto :fail

:reset
echo.
echo  This DELETES every account, company, record and uploaded file of this
echo  installation, and its generated secrets. It cannot be undone.
echo.
set "CONFIRM="
set /p "CONFIRM=Type DELETE to continue: "
if not "%CONFIRM%"=="DELETE" (
  echo Nothing was deleted.
  goto :done
)
call :stop_services
call :find_pg
if not errorlevel 1 if exist "%PGDATA%\PG_VERSION" "%PGBIN%\pg_ctl.exe" stop -D "%PGDATA%" -m fast >nul 2>nul
rem Keep .local\tools (the downloaded programs); remove all data and secrets.
for %%f in (pgdata files pyenv logs downloads) do if exist "%LOCAL%\%%f" rmdir /s /q "%LOCAL%\%%f"
if exist "%SETTINGS%" del /q "%SETTINGS%"
echo Everything was removed. Run run-crm-local.bat to start fresh.
goto :done

rem ===========================================================================
rem  Tools. Anything already installed is used. Anything missing is downloaded
rem  straight from its publisher (winget is not needed). Node.js, PostgreSQL and
rem  Python go into .local\tools for this project only; Rust goes into your user
rem  profile, and the C++ build tools are installed for Windows (it asks first).
rem ===========================================================================
:download
rem  %1 = address, %2 = file. curl.exe (in Windows 10 and 11) is fast and shows
rem  progress; Windows PowerShell, without its slow progress bar, is the fallback.
set "DL_URL=%~1"
set "DL_OUT=%~2"
if not exist "%DL%" mkdir "%DL%"
where curl.exe >nul 2>nul
if errorlevel 1 goto :download_ps
curl.exe -fL --retry 3 --retry-delay 2 --progress-bar -o "%DL_OUT%" "%DL_URL%"
if not errorlevel 1 exit /b 0
:download_ps
powershell -NoProfile -ExecutionPolicy Bypass -Command "$ProgressPreference='SilentlyContinue'; [Net.ServicePointManager]::SecurityProtocol=[Net.SecurityProtocolType]::Tls12; try { Invoke-WebRequest -UseBasicParsing -Uri $env:DL_URL -OutFile $env:DL_OUT; exit 0 } catch { Write-Host ('  Download failed: ' + $env:DL_URL + ' - ' + $_.Exception.Message); exit 1 }"
exit /b %errorlevel%

:verify
rem  %1 = file, %2 = expected SHA-256
set "VF_FILE=%~1"
set "VF_SHA=%~2"
powershell -NoProfile -ExecutionPolicy Bypass -Command "if ((Get-FileHash -Algorithm SHA256 -LiteralPath $env:VF_FILE).Hash -eq $env:VF_SHA.Trim().ToUpper()) { exit 0 } else { Write-Host '  The download is damaged (checksum does not match).'; exit 1 }"
exit /b %errorlevel%

:unzip
rem  %1 = zip, %2 = folder. tar.exe ships with Windows 10 and 11; Expand-Archive is the fallback.
rem  UZ_ONLY, if set, names the folders inside the zip to unpack (tar only).
set "UZ_ZIP=%~1"
set "UZ_DIR=%~2"
if not exist "%UZ_DIR%" mkdir "%UZ_DIR%"
tar -xf "%UZ_ZIP%" -C "%UZ_DIR%" %UZ_ONLY% >nul 2>nul
if not errorlevel 1 exit /b 0
powershell -NoProfile -ExecutionPolicy Bypass -Command "$ProgressPreference='SilentlyContinue'; Expand-Archive -Force -LiteralPath $env:UZ_ZIP -DestinationPath $env:UZ_DIR"
exit /b %errorlevel%

rem ---------------------------------------------------------------------------
:get_full
rem One download with everything (see .github\workflows\windows-bundle.yml),
rem checksum-checked. Only on the first run; anything missing after it, or if
rem it fails, is fetched tool by tool below.
if defined CRM_BUILD_FROM_SOURCE exit /b 0
if exist "%TOOLS%\full.txt" exit /b 0
echo   Downloading the ready-made package (about 150 MB, once)...
call :download "%BUNDLE_URL%/crm-windows-x64-full.txt" "%DL%\full.txt"
if errorlevel 1 goto :full_failed
set "F_SHA="
set "F_COMMIT="
for /f "usebackq tokens=1,2" %%a in ("%DL%\full.txt") do (
  set "F_SHA=%%a"
  set "F_COMMIT=%%b"
)
del /q "%DL%\full.txt" >nul 2>nul
if not defined F_COMMIT goto :full_failed
call :download "%BUNDLE_URL%/crm-windows-x64-full.zip" "%DL%\full.zip"
if errorlevel 1 goto :full_failed
call :verify "%DL%\full.zip" "%F_SHA%"
if errorlevel 1 goto :full_failed
echo   Unpacking...
if exist "%DL%\full" rmdir /s /q "%DL%\full"
call :unzip "%DL%\full.zip" "%DL%\full"
del /q "%DL%\full.zip" >nul 2>nul
if not exist "%DL%\full\app\crm-api.exe" goto :full_failed
rem A database made earlier by another PostgreSQL version keeps that version.
set "PGV="
if exist "%PGDATA%\PG_VERSION" for /f "usebackq" %%v in ("%PGDATA%\PG_VERSION") do set "PGV=%%v"
if defined PGV if not "%PGV%"=="16" rmdir /s /q "%DL%\full\tools\pgsql"
if not exist "%TOOLS%" mkdir "%TOOLS%"
for %%d in (node python pgsql) do if exist "%DL%\full\tools\%%d" (
  if exist "%TOOLS%\%%d" rmdir /s /q "%TOOLS%\%%d"
  move "%DL%\full\tools\%%d" "%TOOLS%\%%d" >nul
)
if exist "%APP%" rmdir /s /q "%APP%"
move "%DL%\full\app" "%APP%" >nul
rmdir /s /q "%DL%\full" >nul 2>nul
>"%TOOLS%\full.txt" echo %F_COMMIT%
set "API_EXE=%APP%\crm-api.exe"
set "WEB_DIR=%APP%\standalone"
if exist "%TOOLS%\python\crm-ai.txt" set "AI_PY=%TOOLS%\python\python.exe"
exit /b 0
:full_failed
del /q "%DL%\full.zip" >nul 2>nul
if exist "%DL%\full" rmdir /s /q "%DL%\full"
echo   The ready-made package could not be downloaded; getting each tool instead.
exit /b 0

:find_pg
set "PGBIN="
if exist "%TOOLS%\pgsql\bin\pg_ctl.exe" set "PGBIN=%TOOLS%\pgsql\bin"
if defined PGBIN exit /b 0
for /d %%d in ("%ProgramFiles%\PostgreSQL\*") do if exist "%%~d\bin\pg_ctl.exe" set "PGBIN=%%~d\bin"
if defined PGBIN exit /b 0
exit /b 1

:need_postgres
call :find_pg
if not errorlevel 1 goto :need_vcredist
echo   Downloading PostgreSQL %PG_VERSION% (portable, about 300 MB)...
call :download "https://get.enterprisedb.com/postgresql/postgresql-%PG_VERSION%-windows-x64-binaries.zip" "%DL%\pgsql.zip"
if errorlevel 1 goto :pg_manual
echo   Unpacking PostgreSQL...
rem Only the server itself: pgAdmin, the documentation and debug symbols are skipped.
set "UZ_ONLY=pgsql/bin pgsql/lib pgsql/share"
call :unzip "%DL%\pgsql.zip" "%TOOLS%"
set "UZ_ONLY="
del /q "%DL%\pgsql.zip" >nul 2>nul
call :find_pg
if errorlevel 1 goto :pg_manual
:need_vcredist
rem PostgreSQL needs the Microsoft C++ runtime: next to it (the full package) or in Windows.
if exist "%PGBIN%\vcruntime140.dll" if exist "%PGBIN%\msvcp140.dll" exit /b 0
if exist "%SystemRoot%\System32\vcruntime140.dll" if exist "%SystemRoot%\System32\msvcp140.dll" exit /b 0
echo   Installing the Microsoft Visual C++ runtime (Windows asks for permission)...
call :download "https://aka.ms/vs/17/release/vc_redist.x64.exe" "%DL%\vc_redist.x64.exe"
if errorlevel 1 goto :vc_manual
"%DL%\vc_redist.x64.exe" /install /quiet /norestart
if exist "%SystemRoot%\System32\vcruntime140.dll" exit /b 0
:vc_manual
echo Install the "Microsoft Visual C++ Redistributable (x64)" from
echo https://learn.microsoft.com/cpp/windows/latest-supported-vc-redist and run this file again.
exit /b 1
:pg_manual
echo PostgreSQL could not be set up. Install PostgreSQL 16 from
echo https://www.postgresql.org/download/windows/ and run this file again.
exit /b 1

rem ---------------------------------------------------------------------------
:node_ok
node -e "process.exit(+process.versions.node.split('.')[0]>=20?0:1)" >nul 2>nul
exit /b %errorlevel%

:need_node
call :node_ok
if not errorlevel 1 exit /b 0
echo   Downloading Node.js 22 (portable)...
set "NODE_SHA="
set "NODE_ZIP="
for /f "usebackq tokens=1,2" %%a in (`powershell -NoProfile -ExecutionPolicy Bypass -Command "$ProgressPreference='SilentlyContinue'; [Net.ServicePointManager]::SecurityProtocol=[Net.SecurityProtocolType]::Tls12; (Invoke-WebRequest -UseBasicParsing 'https://nodejs.org/dist/latest-v22.x/SHASUMS256.txt').Content -split [char]10 | Where-Object { $_ -match 'node-v[0-9.]+-win-x64\.zip$' } | Select-Object -First 1"`) do (
  set "NODE_SHA=%%a"
  set "NODE_ZIP=%%b"
)
if not defined NODE_ZIP goto :node_manual
call :download "https://nodejs.org/dist/latest-v22.x/%NODE_ZIP%" "%DL%\node.zip"
if errorlevel 1 goto :node_manual
call :verify "%DL%\node.zip" "%NODE_SHA%"
if errorlevel 1 goto :node_manual
if exist "%TOOLS%\node" rmdir /s /q "%TOOLS%\node"
call :unzip "%DL%\node.zip" "%TOOLS%"
del /q "%DL%\node.zip" >nul 2>nul
move "%TOOLS%\%NODE_ZIP:.zip=%" "%TOOLS%\node" >nul
call :node_ok
if not errorlevel 1 exit /b 0
:node_manual
echo Node.js could not be set up. Install Node.js 22 LTS from https://nodejs.org
echo and run this file again.
exit /b 1

rem ---------------------------------------------------------------------------
:find_python
set "PY="
if exist "%TOOLS%\python\python.exe" set PY="%TOOLS%\python\python.exe"
if defined PY exit /b 0
py -3.13 -c "import sys" >nul 2>nul
if not errorlevel 1 set "PY=py -3.13"
if defined PY exit /b 0
py -3.12 -c "import sys" >nul 2>nul
if not errorlevel 1 set "PY=py -3.12"
if defined PY exit /b 0
if exist "%LOCALAPPDATA%\Programs\Python\Python313\python.exe" set PY="%LOCALAPPDATA%\Programs\Python\Python313\python.exe"
if defined PY exit /b 0
if exist "%LOCALAPPDATA%\Programs\Python\Python312\python.exe" set PY="%LOCALAPPDATA%\Programs\Python\Python312\python.exe"
if defined PY exit /b 0
exit /b 1

:need_python
if exist "%AI_PY%" exit /b 0
call :find_python
if not errorlevel 1 exit /b 0
echo   Downloading Python %PY_VERSION% (for this project only, into .local\tools\python)...
rem The official CPython build that python.org publishes on NuGet: a plain zip, no installer.
call :download "https://api.nuget.org/v3-flatcontainer/python/%PY_VERSION%/python.%PY_VERSION%.nupkg" "%DL%\python.zip"
if errorlevel 1 goto :py_manual
if exist "%DL%\python" rmdir /s /q "%DL%\python"
mkdir "%DL%\python"
call :unzip "%DL%\python.zip" "%DL%\python"
del /q "%DL%\python.zip" >nul 2>nul
if exist "%TOOLS%\python" rmdir /s /q "%TOOLS%\python"
move "%DL%\python\tools" "%TOOLS%\python" >nul
rmdir /s /q "%DL%\python" >nul 2>nul
call :find_python
if not errorlevel 1 exit /b 0
:py_manual
echo Python could not be set up. Install Python 3.13 from https://www.python.org/downloads/
echo and run this file again.
exit /b 1

rem ---------------------------------------------------------------------------
:has_cpp_tools
if not exist "%VSWHERE%" exit /b 1
set "VSPATH="
for /f "usebackq delims=" %%i in (`"%VSWHERE%" -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath`) do set "VSPATH=%%i"
if defined VSPATH exit /b 0
exit /b 1

:need_rust
rem A built API does not need Rust again (until update).
if exist "%API_EXE%" if not defined FORCE_BUILD exit /b 0
call :has_cpp_tools
if not errorlevel 1 goto :need_rustup
echo   Installing the Microsoft C++ build tools, needed once to build the API.
echo   About 3 GB; Windows asks for permission; this takes 10-30 minutes...
call :download "https://aka.ms/vs/17/release/vs_BuildTools.exe" "%DL%\vs_BuildTools.exe"
if errorlevel 1 goto :cpp_manual
"%DL%\vs_BuildTools.exe" --quiet --wait --norestart --nocache --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended
del /q "%DL%\vs_BuildTools.exe" >nul 2>nul
call :has_cpp_tools
if not errorlevel 1 goto :need_rustup
:cpp_manual
echo The C++ build tools are not installed. Install "Build Tools for Visual Studio 2022"
echo from https://visualstudio.microsoft.com/downloads/ with "Desktop development with C++",
echo restart Windows, and run this file again.
exit /b 1
:need_rustup
where cargo >nul 2>nul
if not errorlevel 1 exit /b 0
echo   Downloading Rust...
set "RUSTUP_URL=https://static.rust-lang.org/rustup/dist/x86_64-pc-windows-msvc/rustup-init.exe"
call :download "%RUSTUP_URL%" "%DL%\rustup-init.exe"
if errorlevel 1 goto :rust_manual
call :download "%RUSTUP_URL%.sha256" "%DL%\rustup-init.sha256"
if errorlevel 1 goto :rust_manual
set "RUSTUP_SHA="
set /p RUSTUP_SHA=<"%DL%\rustup-init.sha256"
call :verify "%DL%\rustup-init.exe" "%RUSTUP_SHA%"
if errorlevel 1 goto :rust_manual
echo   Installing Rust (a few minutes)...
"%DL%\rustup-init.exe" -y --default-toolchain stable --profile minimal > "%LOGS%\rustup.log" 2>&1
del /q "%DL%\rustup-init.exe" "%DL%\rustup-init.sha256" >nul 2>nul
where cargo >nul 2>nul
if not errorlevel 1 exit /b 0
:rust_manual
echo Rust could not be set up. Install it from https://rustup.rs and run this file again.
exit /b 1
rem ===========================================================================
rem  Settings: generated once with long random secrets, kept in .local
rem ===========================================================================
:ensure_settings
if exist "%SETTINGS%" exit /b 0
if exist "%PGDATA%\PG_VERSION" (
  echo.
  echo The database from an earlier install exists, but .local\settings.env is
  echo missing. New secrets would not match it. Put the old file back, or run:
  echo   run-crm-local.bat reset   to delete everything and start fresh.
  exit /b 1
)
if not exist "%LOCAL%" mkdir "%LOCAL%"
echo.
echo  Optional: an Anthropic API key turns on the AI assistant. Without one the
echo  assistant is switched off and everything else works. You can add it later
echo  in .local\settings.env as ANTHROPIC_API_KEY=...
set "CRM_AI_KEY="
set /p "CRM_AI_KEY=Paste the key, or just press Enter to skip: "
powershell -NoProfile -ExecutionPolicy Bypass -Command "$ErrorActionPreference='Stop'; $rng=[Security.Cryptography.RandomNumberGenerator]::Create(); function Bytes($n){$b=New-Object byte[] $n; $rng.GetBytes($b); $b}; function Hex($n){(Bytes $n | ForEach-Object { $_.ToString('x2') }) -join ''}; $key=([string]$env:CRM_AI_KEY).Trim(); $lines=@('# Generated by run-crm-local.bat. Keep this file private; the database only opens with these passwords.', ('PG_SUPER_PASSWORD='+(Hex 24)), ('CRM_OWNER_PASSWORD='+(Hex 24)), ('CRM_APP_PASSWORD='+(Hex 24)), ('JWT_SECRET='+(Hex 32)), ('DATA_ENCRYPTION_KEY='+[Convert]::ToBase64String((Bytes 32))), ('INTELLIGENCE_INTERNAL_SECRET='+(Hex 32)), ('ANTHROPIC_API_KEY='+$key)); [IO.File]::WriteAllText($env:SETTINGS, (($lines -join [Environment]::NewLine)+[Environment]::NewLine), (New-Object Text.UTF8Encoding $false))"
set "CRM_AI_KEY="
if exist "%SETTINGS%" exit /b 0
echo Could not create .local\settings.env
exit /b 1

:load_settings
for /f "usebackq eol=# tokens=1,* delims==" %%a in ("%SETTINGS%") do set "%%a=%%b"
exit /b 0

rem ===========================================================================
rem  Database: a private PostgreSQL cluster in .local\pgdata on port 5433
rem ===========================================================================
:start_db
call :find_pg
if errorlevel 1 exit /b 1
set "NEW_DB="
if exist "%PGDATA%\PG_VERSION" goto :db_run
echo   Creating the database (first run)...
set "PWFILE=%LOCAL%\pg-init.tmp"
powershell -NoProfile -Command "[IO.File]::WriteAllText($env:PWFILE, $env:PG_SUPER_PASSWORD)"
"%PGBIN%\initdb.exe" -D "%PGDATA%" -U postgres --pwfile="%PWFILE%" -A scram-sha-256 -E UTF8 --locale=C > "%LOGS%\initdb.log" 2>&1
set "INITDB_RC=%errorlevel%"
del /q "%PWFILE%" >nul 2>nul
if not "%INITDB_RC%"=="0" (
  echo Creating the database failed. See .local\logs\initdb.log
  exit /b 1
)
set "NEW_DB=1"
:db_run
"%PGBIN%\pg_ctl.exe" status -D "%PGDATA%" >nul 2>nul
if not errorlevel 1 goto :db_ready
rem Its own window, so closing this one never takes the database down with it.
start "CRM Database" /min cmd /c ""%~f0" __db"
set /a DB_WAIT=0
:db_wait
timeout /t 2 /nobreak >nul
"%PGBIN%\pg_isready.exe" -h localhost -p %PGPORT% -q
if not errorlevel 1 goto :db_ready
set /a DB_WAIT+=1
if %DB_WAIT% lss 45 goto :db_wait
echo The database did not start. See .local\logs\postgres.log
exit /b 1
:db_ready
if not defined NEW_DB exit /b 0
echo   Creating the database roles...
set "PGPASSWORD=%PG_SUPER_PASSWORD%"
"%PGBIN%\psql.exe" -h localhost -p %PGPORT% -U postgres -d postgres -v ON_ERROR_STOP=1 -q -c "CREATE ROLE crm_owner LOGIN CREATEROLE PASSWORD '%CRM_OWNER_PASSWORD%'" -c "CREATE ROLE crm_app LOGIN NOBYPASSRLS PASSWORD '%CRM_APP_PASSWORD%'" -c "GRANT crm_app TO crm_owner WITH ADMIN OPTION" -c "CREATE DATABASE crm OWNER crm_owner" > "%LOGS%\roles.log" 2>&1
set "ROLES_RC=%errorlevel%"
set "PGPASSWORD="
if "%ROLES_RC%"=="0" exit /b 0
echo Creating the database roles failed. See .local\logs\roles.log
exit /b 1

rem ===========================================================================
rem  Build (only what is missing, or everything after update)
rem ===========================================================================
:build
call :get_bundle
if errorlevel 1 goto :build_source
set "API_EXE=%APP%\crm-api.exe"
set "WEB_DIR=%APP%\standalone"
goto :build_ai
:build_source
set "API_EXE=%ROOT%backend\target\release\crm-api.exe"
set "WEB_DIR=%ROOT%frontend\.next\standalone"
call :need_rust
if errorlevel 1 exit /b 1
if exist "%API_EXE%" if not defined FORCE_BUILD goto :build_ai
echo   Building the API (Rust; 10-20 minutes the first time)...
pushd "%ROOT%backend"
cargo build --release --locked --bin crm-api > "%LOGS%\build-api.log" 2>&1
set "RC=%errorlevel%"
popd
if not "%RC%"=="0" (
  echo Building the API failed. See .local\logs\build-api.log
  exit /b 1
)
:build_ai
if not "%AI_PY%"=="%TOOLS%\python\python.exe" goto :build_venv
if not defined FORCE_BUILD goto :build_web
echo   Updating the AI service's packages...
"%AI_PY%" -m pip install --disable-pip-version-check -q "%ROOT%services\intelligence" > "%LOGS%\build-ai.log" 2>&1
if errorlevel 1 (
  echo Updating the AI service failed. See .local\logs\build-ai.log
  exit /b 1
)
goto :build_web
:build_venv
if exist "%VENV%\Scripts\python.exe" if not defined FORCE_BUILD goto :build_web
echo   Setting up the AI service (Python)...
if not exist "%VENV%\Scripts\python.exe" %PY% -m venv "%VENV%" > "%LOGS%\build-ai.log" 2>&1
"%VENV%\Scripts\python.exe" -m pip install --disable-pip-version-check -q "%ROOT%services\intelligence" >> "%LOGS%\build-ai.log" 2>&1
if errorlevel 1 (
  echo Setting up the AI service failed. See .local\logs\build-ai.log
  exit /b 1
)
:build_web
if "%WEB_DIR%"=="%APP%\standalone" exit /b 0
if exist "%WEB_DIR%\server.js" if not defined FORCE_BUILD exit /b 0
echo   Building the web app (Node.js; a few minutes)...
pushd "%ROOT%frontend"
set "NEXT_PUBLIC_API_URL=http://localhost:8080"
set "NEXT_TELEMETRY_DISABLED=1"
call npm ci --no-audit --no-fund > "%LOGS%\build-web.log" 2>&1
if errorlevel 1 goto :build_web_failed
call npm run build >> "%LOGS%\build-web.log" 2>&1
if errorlevel 1 goto :build_web_failed
rem The standalone server needs the static files and public folder next to it.
robocopy ".next\static" ".next\standalone\.next\static" /e /nfl /ndl /njh /njs /np >nul
robocopy "public" ".next\standalone\public" /e /nfl /ndl /njh /njs /np >nul
popd
exit /b 0
:build_web_failed
popd
echo Building the web app failed. See .local\logs\build-web.log
exit /b 1

:get_bundle
rem The ready-made API and web app for Windows, built by GitHub from this
rem project (.github\workflows\windows-bundle.yml), checksum-checked.
if defined CRM_BUILD_FROM_SOURCE exit /b 1
if exist "%APP%\crm-api.exe" if exist "%APP%\standalone\server.js" if not defined FORCE_BUILD exit /b 0
echo   Downloading the ready-made app...
call :download "%BUNDLE_URL%/crm-windows-x64.txt" "%DL%\bundle.txt"
if errorlevel 1 goto :bundle_failed
set "B_SHA="
set "B_COMMIT="
for /f "usebackq tokens=1,2" %%a in ("%DL%\bundle.txt") do (
  set "B_SHA=%%a"
  set "B_COMMIT=%%b"
)
del /q "%DL%\bundle.txt" >nul 2>nul
if not defined B_COMMIT goto :bundle_failed
set "HAVE_COMMIT="
if exist "%APP%\commit.txt" set /p HAVE_COMMIT=<"%APP%\commit.txt"
if exist "%APP%\crm-api.exe" if "%HAVE_COMMIT%"=="%B_COMMIT%" (
  echo   The ready-made app is already the latest.
  exit /b 0
)
call :download "%BUNDLE_URL%/crm-windows-x64.zip" "%DL%\bundle.zip"
if errorlevel 1 goto :bundle_failed
call :verify "%DL%\bundle.zip" "%B_SHA%"
if errorlevel 1 goto :bundle_failed
if exist "%DL%\app" rmdir /s /q "%DL%\app"
call :unzip "%DL%\bundle.zip" "%DL%\app"
del /q "%DL%\bundle.zip" >nul 2>nul
if not exist "%DL%\app\crm-api.exe" goto :bundle_failed
if not exist "%DL%\app\standalone\server.js" goto :bundle_failed
>"%DL%\app\commit.txt" echo %B_COMMIT%
if exist "%APP%" rmdir /s /q "%APP%"
move "%DL%\app" "%APP%" >nul
if errorlevel 1 goto :bundle_failed
exit /b 0
:bundle_failed
del /q "%DL%\bundle.zip" >nul 2>nul
if exist "%DL%\app" rmdir /s /q "%DL%\app"
if exist "%APP%\crm-api.exe" if exist "%APP%\standalone\server.js" (
  echo   Could not get a newer ready-made app; keeping the one already here.
  exit /b 0
)
echo   The ready-made app could not be downloaded; building from the source code instead.
exit /b 1

:migrate
"%API_EXE%" migrate > "%LOGS%\migrate.log" 2>&1
if not errorlevel 1 exit /b 0
echo Updating the database failed. See .local\logs\migrate.log
exit /b 1

rem ===========================================================================
rem  Services
rem ===========================================================================
:stop_services
rem Finds this installation's service processes by their command lines (window titles are
rem not reliable under Windows Terminal). The database is stopped separately with pg_ctl.
powershell -NoProfile -ExecutionPolicy Bypass -Command "$r=$env:ROOT.TrimEnd('\'); Get-CimInstance Win32_Process | Where-Object { $c=[string]$_.CommandLine; $c.IndexOf($r, [StringComparison]::OrdinalIgnoreCase) -ge 0 -and $c -match ' __(api|web|ai)\b|crm-api\.exe|pyenv|tools\\python\\python\.exe|standalone\\server\.js' } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }"
exit /b 0

:svc_api
title CRM API
call :load_settings
call :api_env
"%API_EXE%" serve >> "%LOGS%\api.log" 2>&1
exit /b

:svc_ai
title CRM AI
call :load_settings
set "INTELLIGENCE_ENV=development"
set "INTELLIGENCE_CORE_API_URL=http://127.0.0.1:8080"
cd /d "%ROOT%services\intelligence"
"%AI_PY%" -m uvicorn --factory app.main:create_app --host 127.0.0.1 --port 8090 >> "%LOGS%\ai.log" 2>&1
exit /b

:svc_web
title CRM Web
set "NODE_ENV=production"
set "PORT=3000"
set "HOSTNAME=127.0.0.1"
cd /d "%WEB_DIR%"
node "%WEB_DIR%\server.js" >> "%LOGS%\web.log" 2>&1
exit /b

:svc_db
title CRM Database
call :find_pg
"%PGBIN%\pg_ctl.exe" start -D "%PGDATA%" -w -t 60 -l "%LOGS%\postgres.log" -o "-p %PGPORT% -c listen_addresses=localhost" >nul 2>&1
if errorlevel 1 exit /b 1
rem Keep this window (the server's console) open while the server runs.
:svc_db_keep
timeout /t 10 /nobreak >nul
"%PGBIN%\pg_ctl.exe" status -D "%PGDATA%" >nul 2>nul
if not errorlevel 1 goto :svc_db_keep
exit /b 0

:api_env
set "APP_ENV=development"
set "BIND_ADDR=127.0.0.1:8080"
set "DATABASE_URL=postgres://crm_app:%CRM_APP_PASSWORD%@localhost:%PGPORT%/crm"
set "MIGRATION_DATABASE_URL=postgres://crm_owner:%CRM_OWNER_PASSWORD%@localhost:%PGPORT%/crm"
set "CORS_ALLOWED_ORIGINS=http://localhost:3000"
set "PUBLIC_WEB_URL=http://localhost:3000"
set "STORAGE_BACKEND=fs"
set "STORAGE_DIR=%LOCAL%\files"
set "INTELLIGENCE_URL=http://127.0.0.1:8090"
set "LOG_FORMAT=pretty"
exit /b 0

rem  Wait up to 5 minutes for the web app and the API.
:wait_web
powershell -NoProfile -ExecutionPolicy Bypass -Command "$end=(Get-Date).AddMinutes(5); while((Get-Date) -lt $end){ try { $r=Invoke-WebRequest -UseBasicParsing -TimeoutSec 5 'http://127.0.0.1:3000/login'; $a=Invoke-WebRequest -UseBasicParsing -TimeoutSec 5 'http://127.0.0.1:8080/health/ready'; if($r.StatusCode -eq 200 -and $a.StatusCode -eq 200){ exit 0 } } catch {}; Write-Host -NoNewline '.'; Start-Sleep -Seconds 3 }; exit 1"
exit /b %errorlevel%

rem ===========================================================================
:not_ready
echo.
echo The services started but the app did not answer in time.
echo Look in .local\logs (api.log, web.log) or run:  run-crm-local.bat logs
echo Another program may already use port 3000 or 8080.
goto :fail

:fail
echo.
pause
exit /b 1

:done
echo.
pause
exit /b 0
