"""Driver app v0.1.30 (George, 30 Nov): lap recordings cleanup.
- At start: lap folders whose newest file is older than 30 days are deleted (any name, also from before 0.1.29);
  then, while laps\\ is over 2 GB, the oldest folders go. The newest folder is spared the cap (a restart reopens it).
- At a new session: the same, never touching the current session's folder.
- Loose files in laps\\ and the session log are left alone; the app keeps recording.
Sparse 1 GB files stand in for big folders (no real disk used). Real driver app (fake cars, 10×), own APPDATA.
Usage: python3 v0130_e2e.py /path/to/arion-pitwall-agent"""
import subprocess, time, sys, os, shutil, glob
BIN = sys.argv[1]; ok = fail = 0
APP = '/tmp/arion-v0130-appdata'; LAPS = APP + '/ARION Pit Wall/laps'
shutil.rmtree(APP, ignore_errors=True); os.makedirs(LAPS)
def chk(n, c, info=''):
    global ok, fail
    if c: ok += 1; print('PASS', n)
    else: fail += 1; print('FAIL', n, str(info)[:700])
GB = 1024 ** 3; DAY = 86400; now = time.time()
def mk(name, size, days, fn='own_lap001.lap'):
    d = os.path.join(LAPS, name); os.makedirs(d, exist_ok=True); f = os.path.join(d, fn)
    with open(f, 'wb') as h: h.truncate(size)
    os.utime(f, (now - days * DAY - 60, now - days * DAY - 60))
mk('100_Monza_s10', 300_000, 40)            # 0.1.29 name, older than 30 days
mk('Monza_s5', 300_000, 90)                 # name from before 0.1.29, very old
mk('200_Spa_s10', GB, 3)                    # big, oldest of the recent ones
mk('300_Fuji_s10', GB, 2)
mk('400_Imola_s10', GB, 1)                  # newest: spared the cap at start
mk('400_Imola_s10', 5000, 1, 'best_car5.lap')
open(os.path.join(LAPS, 'readme.txt'), 'w').write('loose files stay')
import portwait; portwait.wait_free()
env = {**os.environ, 'APPDATA': APP}
ag = subprocess.Popen([BIN, '--key', 'arion_tk_' + 'ab' * 32, '--fake', '--fake-speed', '10', '--url', 'http://127.0.0.1:9',
                       '--apikey', 'x', '--seconds', '40'], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
time.sleep(1.2)
names = lambda: sorted(os.listdir(LAPS))
# the fake session starts within a second or two; check right after start and again once it is recording
s0 = names()
chk('start: the folders older than 30 days are gone (both name styles)', '100_Monza_s10' not in s0 and 'Monza_s5' not in s0, s0)
chk('start: loose files left alone', 'readme.txt' in s0, s0)
chk('start or first session: the oldest big folder went for the 2 GB cap', '200_Spa_s10' not in s0, s0)
time.sleep(20)
s1 = names()
new = [n for n in s1 if n not in ('200_Spa_s10', '300_Fuji_s10', '400_Imola_s10', 'readme.txt')]
chk('the fake session records into its own new folder', len(new) == 1 and glob.glob(os.path.join(LAPS, new[0], 'own_lap*.lap')), s1)
size = sum(os.path.getsize(f) for f in glob.glob(LAPS + '/*/*'))
chk('new session: laps folder back under 2 GB, oldest first (Fuji went, newest Imola kept)',
    size <= 2 * GB and '300_Fuji_s10' not in s1 and '400_Imola_s10' in s1, (s1, size))
chk('the session log is untouched by the lap cleanup', len(glob.glob(APP + '/ARION Pit Wall/sessions/*')) >= 1)
ag.wait(timeout=60)
chk('the app ran to the end without crashing', ag.returncode == 0, ag.returncode)
s2 = names()
chk('nothing else deleted afterwards (current session and Imola stay)', set(new + ['400_Imola_s10', 'readme.txt']) <= set(s2), s2)
shutil.rmtree(APP, ignore_errors=True)
print(f'\n{ok} passed, {fail} failed'); sys.exit(1 if fail else 0)
