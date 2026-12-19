@echo off
rem ===========================================================================
rem  Ledger CRM - one file to install and run everything on Windows.
rem
rem    run-crm.bat            install what is missing, build, start, open browser
rem    run-crm.bat stop       stop everything (your data is kept)
rem    run-crm.bat status     show what is running
rem    run-crm.bat logs       follow the logs (Ctrl+C to leave)
rem    run-crm.bat update     get the latest code (git pull), rebuild, restart
rem    run-crm.bat reset      DELETE all data and secrets, start from nothing
rem    run-crm.bat email      set up sending email (Gmail or any provider)
rem
rem  Needs Windows 10/11 (64-bit). Docker Desktop is installed with winget
rem  if it is missing. The first build takes 10-20 minutes; later starts are
rem  quick. Everything listens on this computer only (127.0.0.1).
rem ===========================================================================
setlocal EnableExtensions DisableDelayedExpansion
title Ledger CRM
cd /d "%~dp0"

if not exist "infra\docker-compose.yml" (
  echo This file must stay in the main folder of the CRM project.
  goto :fail
)

set "COMPOSE=docker compose -f infra\docker-compose.yml --env-file .env"
set "ACTION=%~1"
if "%ACTION%"=="" set "ACTION=start"

if /i "%ACTION%"=="start"  goto :start
if /i "%ACTION%"=="stop"   goto :stop
if /i "%ACTION%"=="status" goto :status
if /i "%ACTION%"=="logs"   goto :logs
if /i "%ACTION%"=="update" goto :update
if /i "%ACTION%"=="reset"  goto :reset
if /i "%ACTION%"=="email"  goto :email
echo Unknown command "%ACTION%".
echo Use: run-crm.bat [start ^| stop ^| status ^| logs ^| update ^| reset ^| email]
exit /b 1

rem ---------------------------------------------------------------------------
:start
call :ensure_docker
if errorlevel 1 goto :fail
call :ensure_env
if errorlevel 1 goto :fail
echo.
echo [3/4] Building and starting the CRM. The first time takes 10-20 minutes...
%COMPOSE% up -d --build
if errorlevel 1 goto :up_failed
echo.
echo [4/4] Waiting for the app to answer...
call :wait_web
if errorlevel 1 goto :not_ready
echo.
echo ===========================================================================
echo  Ledger CRM is running.
echo.
echo    App:   http://localhost:3000   (create your account and company there)
echo    API:   http://localhost:8080
echo.
echo  Stop it with:  run-crm.bat stop      Logs:  run-crm.bat logs
echo ===========================================================================
start "" "http://localhost:3000"
goto :done

rem ---------------------------------------------------------------------------
:stop
call :ensure_docker
if errorlevel 1 goto :fail
%COMPOSE% down
echo Stopped. Your data is kept; run-crm.bat starts it again.
goto :done

:status
call :ensure_docker
if errorlevel 1 goto :fail
%COMPOSE% ps
goto :done

:logs
call :ensure_docker
if errorlevel 1 goto :fail
%COMPOSE% logs -f --tail 200
goto :done

:update
where git >nul 2>nul
if errorlevel 1 (
  echo Git is not installed, so the code cannot be updated automatically.
  echo Install it with:  winget install -e --id Git.Git
  goto :fail
)
echo Getting the latest code...
git pull --ff-only
if errorlevel 1 (
  echo Could not update the code. If you changed files yourself, keep a copy and try again.
  goto :fail
)
goto :start

:email
if not exist ".env" (
  echo Run run-crm.bat once first, then set up email.
  goto :fail
)
echo.
echo  Email setup. Password resets, team invitations, reminders and approvals
echo  are sent from this address. Any email account works.
echo.
set "EM_FILE=%CD%\.env"
set "EM_OUT=%TEMP%\crm-email-address.txt"
powershell -NoProfile -ExecutionPolicy Bypass -Command "$ErrorActionPreference='Stop'; $addr=([string](Read-Host 'Email address the CRM sends from, e.g. clinic@gmail.com')).Trim(); if($addr -notmatch '^[^@\s<>]+@[^@\s<>]+\.[^@\s<>]+$'){ Write-Host 'That is not an email address.'; exit 1 }; $dom=$addr.Split('@')[1].ToLower(); $known=@{ 'gmail.com'='smtp.gmail.com'; 'googlemail.com'='smtp.gmail.com'; 'yahoo.com'='smtp.mail.yahoo.com'; 'yahoo.co.in'='smtp.mail.yahoo.com'; 'zoho.com'='smtp.zoho.com'; 'zohomail.com'='smtp.zoho.com'; 'zoho.in'='smtp.zoho.in'; 'zohomail.in'='smtp.zoho.in' }; $h=$known[$dom]; $port=465; if($h){ Write-Host ('  Mail server: '+$h+', port 465') } else { Write-Host '  Your email provider tells you its SMTP server, often in its help pages or admin panel.'; $h=([string](Read-Host 'SMTP server, e.g. smtp.yourdomain.com')).Trim(); if($h -notmatch '^[A-Za-z0-9.-]+$'){ Write-Host 'That is not a server name.'; exit 1 }; $p=([string](Read-Host 'Port: 465 or 587 [465]')).Trim(); if($p){ $port=[int]$p } }; $gmail=$h -eq 'smtp.gmail.com'; if($gmail){ Write-Host '  Gmail needs an App Password, not your normal password:'; Write-Host '  turn on 2-Step Verification, then create one at https://myaccount.google.com/apppasswords' } elseif($known[$dom]){ Write-Host '  Use an app password from your email account security settings.' }; $user=([string](Read-Host ('Login name ['+$addr+']'))).Trim(); if(-not $user){ $user=$addr }; $sec=Read-Host 'Password - not shown while you type' -AsSecureString; $pw=[Runtime.InteropServices.Marshal]::PtrToStringBSTR([Runtime.InteropServices.Marshal]::SecureStringToBSTR($sec)); if($gmail){ $pw=$pw -replace '\s','' }; if(-not $pw){ Write-Host 'No password given.'; exit 1 }; $name=([string](Read-Host 'Sender name people see [Ledger CRM]')) -replace '[<>,;:\\\[\]()@#$]',''; $name=$name.Trim(); if(-not $name){ $name='Ledger CRM' }; $cred=[Uri]::EscapeDataString($user)+':'+[Uri]::EscapeDataString($pw)+'@'+$h; if($port -eq 465){ $url='smtps://'+$cred+':465' } else { $url='smtp://'+$cred+':'+$port+'?tls=required' }; $f=$env:EM_FILE; $lines=@(); if(Test-Path -LiteralPath $f){ $lines=@(Get-Content -LiteralPath $f | Where-Object { $_ -notmatch '^(SMTP_URL|MAIL_FROM)=' }) }; $lines+=('SMTP_URL='+$url); $lines+=('MAIL_FROM='+$name+' <'+$addr+'>'); [IO.File]::WriteAllText($f, (($lines -join [char]10)+[char]10), (New-Object Text.UTF8Encoding $false)); [IO.File]::WriteAllText($env:EM_OUT, $addr); Write-Host '  Saved.'"
if errorlevel 1 goto :fail
set "TEST_TO="
set /p TEST_TO=<"%EM_OUT%"
del /q "%EM_OUT%" >nul 2>nul
echo   Restarting the API with these settings...
%COMPOSE% up -d --build api
if errorlevel 1 goto :fail
echo   Sending a test email to %TEST_TO%...
%COMPOSE% exec -T api crm-api mail-test "%TEST_TO%"
if errorlevel 1 goto :email_failed
echo   Test email sent. Look in the inbox, and the spam folder, of %TEST_TO%.
goto :done
:email_failed
echo.
echo The test email could not be sent; the settings are saved anyway.
echo  - Gmail, Yahoo, Zoho: use an App Password, not your normal password.
echo  - Check the server name and port with your email provider.
echo Run %~nx0 email again to change them.
goto :fail

:reset
echo.
echo  This DELETES every account, company, record and uploaded file of this
echo  installation, and the generated secrets (.env). It cannot be undone.
echo.
set "CONFIRM="
set /p "CONFIRM=Type DELETE to continue: "
if not "%CONFIRM%"=="DELETE" (
  echo Nothing was deleted.
  goto :done
)
call :ensure_docker
if errorlevel 1 goto :fail
rem Remove the containers and data volumes by name: works even if .env is already gone.
for /f %%c in ('docker ps -aq --filter "label=com.docker.compose.project=crm"') do docker rm -f %%c >nul
for %%v in (pgdata minio prometheus grafana) do docker volume rm -f crm_%%v >nul 2>nul
if exist ".env" del /q ".env"
echo Everything was removed. Run run-crm.bat to start fresh.
goto :done

rem ---------------------------------------------------------------------------
rem  [1/4] Docker Desktop: install if missing, start it if it is not running.
:ensure_docker
echo [1/4] Checking Docker...
where docker >nul 2>nul
if errorlevel 1 goto :install_docker
docker info >nul 2>nul
if not errorlevel 1 exit /b 0
echo Docker is installed but not running. Starting Docker Desktop...
if exist "%ProgramFiles%\Docker\Docker\Docker Desktop.exe" start "" "%ProgramFiles%\Docker\Docker\Docker Desktop.exe"
set /a DOCKER_WAIT=0
:wait_docker
timeout /t 5 /nobreak >nul
docker info >nul 2>nul
if not errorlevel 1 exit /b 0
set /a DOCKER_WAIT+=1
if %DOCKER_WAIT% lss 60 goto :wait_docker
echo.
echo Docker did not start within 5 minutes. Open Docker Desktop yourself,
echo wait until it says "Engine running", then run this file again.
echo If it asks for WSL, open PowerShell as administrator, run:  wsl --install
echo and restart Windows.
exit /b 1

:install_docker
echo Docker Desktop is not installed.
where winget >nul 2>nul
if errorlevel 1 (
  echo Install it from https://www.docker.com/products/docker-desktop/ and run this file again.
  exit /b 1
)
echo Installing Docker Desktop with winget. Windows may ask for permission...
winget install -e --id Docker.DockerDesktop --accept-package-agreements --accept-source-agreements
if errorlevel 1 (
  echo The installation did not finish. Install Docker Desktop from
  echo https://www.docker.com/products/docker-desktop/ and run this file again.
  exit /b 1
)
echo.
echo Docker Desktop is installed. Now:
echo   1. Restart Windows.
echo   2. Open Docker Desktop once and accept its terms.
echo   3. Run run-crm.bat again.
exit /b 1

rem ---------------------------------------------------------------------------
rem  [2/4] Settings: create .env once with long random secrets.
:ensure_env
if exist ".env" (
  echo [2/4] Using the existing settings in .env
  exit /b 0
)
docker volume inspect crm_pgdata >nul 2>nul
if not errorlevel 1 (
  echo.
  echo The database from an earlier install still exists, but its settings file
  echo .env is missing. New secrets would not match it. Put the old .env back in
  echo this folder, or run:  run-crm.bat reset   to delete everything and start fresh.
  exit /b 1
)
echo [2/4] Creating settings with new random secrets in .env ...
echo.
echo  Optional: an Anthropic API key turns on the AI assistant. Without one the
echo  assistant is switched off and everything else works. You can add it later
echo  in .env as ANTHROPIC_API_KEY=...
set "CRM_AI_KEY="
set /p "CRM_AI_KEY=Paste the key, or just press Enter to skip: "
powershell -NoProfile -ExecutionPolicy Bypass -Command "$ErrorActionPreference='Stop'; $rng=[Security.Cryptography.RandomNumberGenerator]::Create(); function Bytes($n){$b=New-Object byte[] $n; $rng.GetBytes($b); $b}; function Hex($n){(Bytes $n | ForEach-Object { $_.ToString('x2') }) -join ''}; $key=([string]$env:CRM_AI_KEY).Trim(); $lines=@('# Generated by run-crm.bat. Keep this file private; deleting it while data exists breaks the database login.', ('POSTGRES_PASSWORD='+(Hex 24)), ('CRM_OWNER_PASSWORD='+(Hex 24)), ('CRM_APP_PASSWORD='+(Hex 24)), ('INTELLIGENCE_INTERNAL_SECRET='+(Hex 32)), 'MINIO_ROOT_USER=crm-minio', ('MINIO_ROOT_PASSWORD='+(Hex 24)), ('JWT_SECRET='+(Hex 32)), ('DATA_ENCRYPTION_KEY='+[Convert]::ToBase64String((Bytes 32))), ('GRAFANA_ADMIN_PASSWORD='+(Hex 16)), ('ANTHROPIC_API_KEY='+$key)); [IO.File]::WriteAllText((Join-Path (Get-Location) '.env'), (($lines -join [char]10)+[char]10), (New-Object Text.UTF8Encoding $false))"
set "CRM_AI_KEY="
if not exist ".env" (
  echo Could not create .env.
  exit /b 1
)
exit /b 0

rem ---------------------------------------------------------------------------
rem  Wait up to 10 minutes for the web app (the API migrates the database first).
:wait_web
powershell -NoProfile -ExecutionPolicy Bypass -Command "$end=(Get-Date).AddMinutes(10); while((Get-Date) -lt $end){ try { $r=Invoke-WebRequest -UseBasicParsing -TimeoutSec 5 'http://localhost:3000/login'; $a=Invoke-WebRequest -UseBasicParsing -TimeoutSec 5 'http://localhost:8080/health/ready'; if($r.StatusCode -eq 200 -and $a.StatusCode -eq 200){ exit 0 } } catch {}; Write-Host -NoNewline '.'; Start-Sleep -Seconds 5 }; exit 1"
exit /b %errorlevel%

rem ---------------------------------------------------------------------------
:up_failed
echo.
echo Starting failed. Common causes:
echo  - Another program already uses port 3000, 5432, 6379, 8080, 8090 or 9000
echo    (for example a local PostgreSQL). Stop it and run this file again.
echo  - Docker Desktop has too little memory: give it at least 4 GB in
echo    Docker Desktop, Settings, Resources.
echo  - No internet connection while downloading.
echo Details:  run-crm.bat logs
goto :fail

:not_ready
echo.
echo The containers started but the app did not answer in time.
echo See what happened with:  run-crm.bat logs
goto :fail

:fail
echo.
pause
exit /b 1

:done
echo.
pause
exit /b 0
