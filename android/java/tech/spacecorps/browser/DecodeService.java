package tech.spacecorps.browser;

import android.Manifest;
import android.app.Service;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.os.Bundle;
import android.os.Build;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.os.Message;
import android.os.Messenger;
import android.os.ParcelFileDescriptor;
import android.os.Process;
import android.os.SystemClock;
import android.system.ErrnoException;
import android.system.Os;
import android.system.OsConstants;
import java.io.File;
import java.io.FileDescriptor;
import java.io.IOException;

/**
 * Non-exported Android isolated UID. No broker callbacks, raw paths, URL,
 * network capability or shared application storage. One request per process.
 * The current proof intentionally exposes no remote image-loading path.
 */
public final class DecodeService extends Service {
    private final Handler main=new Handler(Looper.getMainLooper());
    private boolean started;
    private static native byte[] decodeNative(int format,byte[] encoded);
    private static native long peakRssKiB();
    private final Messenger messenger=new Messenger(new Handler(Looper.getMainLooper()) {
        @Override public void handleMessage(Message m) {
            if(started||m.what!=DecodeWire.REQUEST||m.sendingUid!=getApplicationInfo().uid||m.sendingUid==Process.myUid())return;
            started=true;
            Bundle b=m.getData();
            ParcelFileDescriptor in=b.getParcelable("input"),out=b.getParcelable("output");
            int count=b.getInt("count",-1),format=b.getInt("format",-1);
            long token=b.getLong("token"),generation=b.getLong("generation"),deadline=b.getLong("deadline");
            long now=SystemClock.elapsedRealtime();
            // Even a trickled request or hung native codec cannot keep this normal
            // worker alive indefinitely. Broker also independently times out.
            main.postDelayed(()->Process.killProcess(Process.myPid()),DecodeWire.DEADLINE_MS);
            new Thread(()->{
                try {
                    if(in==null||out==null||count<1||count>DecodeWire.MAX_INPUT||format<1||format>3||
                        token==0||generation<1||deadline<=now||deadline-now>DecodeWire.DEADLINE_MS)
                        return;
                    DecodeWire.nonblocking(in);DecodeWire.nonblocking(out);
                    byte[] pathDigest=new byte[32];
                    int flags=isolationEvidence(pathDigest);
                    if((flags&DecodeWire.INTERNET_DENIED)==0||(Build.VERSION.SDK_INT>=28&&(flags&DecodeWire.OS_ISOLATED)==0))return;
                    byte[] encoded=DecodeWire.read(in,count,DecodeWire.MAX_INPUT,deadline);
                    DecodeWire.eof(in,deadline);
                    System.loadLibrary("space_browser_android");
                    long rssBefore=peakRssKiB(),start=SystemClock.elapsedRealtimeNanos();
                    byte[] result=decodeNative(format,encoded);
                    long decodeNs=SystemClock.elapsedRealtimeNanos()-start,rssAfter=peakRssKiB();
                    if(rssBefore<=0||rssAfter<rssBefore||decodeNs<0||decodeNs>DecodeWire.DEADLINE_MS*1000000L)return;
                    if(result!=null)new DecodeWire.PixelFrame(result); // fail closed before crossing process
                    DecodeWire.write(out,DecodeWire.header(token,generation,Process.myUid(),flags,
                        result==null?DecodeWire.REJECTED:DecodeWire.OK,result==null?0:result.length,pathDigest,rssBefore,rssAfter,decodeNs),deadline);
                    if(result!=null)DecodeWire.write(out,result,deadline);
                }catch(IOException|RuntimeException ignored){
                    // Broker sees incomplete frame/EOF; no untrusted diagnostics.
                }finally{
                    DecodeWire.close(in);DecodeWire.close(out);
                    // No retained realm, encoded bytes, parser state, file handles
                    // or subsequent request on the same isolated process.
                    main.post(()->Process.killProcess(Process.myPid()));
                }
            },"SpaceBrowser-isolated-raster").start();
        }
    });
    @Override public IBinder onBind(Intent intent){return messenger.getBinder();}

    // Test only against a fixed synthetic app-private canary created by the
    // instrumentation fixture. No caller-supplied path, no file content read.
    private int isolationEvidence(byte[] pathDigest){
        int flags=0;
        if(Build.VERSION.SDK_INT>=28&&Process.isIsolated())flags|=DecodeWire.OS_ISOLATED;
        if(checkSelfPermission(Manifest.permission.INTERNET)==PackageManager.PERMISSION_DENIED)
            flags|=DecodeWire.INTERNET_DENIED;
        try{
            // The path comes only from this process's platform app metadata,
            // never from the IPC caller. Report the exact lexical pathname
            // digest without disclosing it or reading the synthetic file.
            File fixed=DecodeWire.fixedCanary(getApplicationInfo().dataDir);
            byte[] digest=DecodeWire.canaryPathDigest(fixed);
            System.arraycopy(digest,0,pathDigest,0,digest.length);
            try{
                FileDescriptor fd=Os.open(fixed.getPath(),OsConstants.O_RDONLY|OsConstants.O_CLOEXEC,0);
                flags|=DecodeWire.CANARY_OPENED;
                try{Os.close(fd);}catch(ErrnoException ignored){}
            }catch(ErrnoException e){
                if(e.errno==OsConstants.EACCES||e.errno==OsConstants.EPERM)flags|=DecodeWire.PRIVATE_CANARY_DENIED;
                else if(e.errno==OsConstants.ENOENT||e.errno==OsConstants.ENOTDIR)flags|=DecodeWire.CANARY_NOT_VISIBLE;
                else flags|=DecodeWire.CANARY_OTHER;
            }
        }catch(IOException e){flags|=DecodeWire.CANARY_OTHER;}
        // No connect attempt or address; a denied INET socket creation is an
        // additional concrete OS check (some OS versions defer enforcement).
        try{FileDescriptor fd=Os.socket(OsConstants.AF_INET,OsConstants.SOCK_STREAM,0);Os.close(fd);}
        catch(ErrnoException e){if(e.errno==OsConstants.EACCES||e.errno==OsConstants.EPERM)flags|=DecodeWire.INET_SOCKET_DENIED;}
        return flags;
    }
}
