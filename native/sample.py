import psutil,sys,time,json,os
p=psutil.Process(int(sys.argv[1]))
while p.is_running():
 d={}
 for x in [p,*p.children(recursive=True)]:
  try:
   with x.oneshot():
    m=x.memory_info()
    c=x.cpu_times()
    d[x.pid]=[x.name(),c.user+c.system,m.rss,m.private]
  except psutil.Error: pass
 print(json.dumps([int(time.time()*1000),d]),flush=True)
 time.sleep(.1)
