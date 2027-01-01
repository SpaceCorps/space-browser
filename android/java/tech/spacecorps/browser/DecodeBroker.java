package tech.spacecorps.browser;

import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.ServiceConnection;
import android.os.Build;
import android.os.Bundle;
import android.os.IBinder;
import android.os.Looper;
import android.os.Message;
import android.os.Messenger;
import android.os.ParcelFileDescriptor;
import android.os.Process;
import android.os.RemoteException;
import android.os.SystemClock;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.security.SecureRandom;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicReference;
import java.util.function.LongSupplier;

/** Broker for one bounded image decode. No remote resource permission is implied. */
final class DecodeBroker {
    private static final AtomicBoolean ACTIVE=new AtomicBoolean();
    private static final SecureRandom RANDOM=new SecureRandom();
    private DecodeBroker(){}
    static final class Result {
        final DecodeWire.PixelFrame frame;
        final int workerUid,flags,encodedBytes,decodedBytes,pipeBytes;
        final long elapsedMs,rssBeforeKiB,rssAfterKiB,decodeNs;
        final byte[] canaryPathDigest;
        Result(DecodeWire.PixelFrame frame,int workerUid,int flags,int encodedBytes,long elapsedMs,byte[] canaryPathDigest,long rssBeforeKiB,long rssAfterKiB,long decodeNs){
            this.frame=frame;this.workerUid=workerUid;this.flags=flags;
            this.encodedBytes=encodedBytes;this.decodedBytes=frame.rgba.length;
            this.pipeBytes=encodedBytes+DecodeWire.HEADER+16+decodedBytes;
            this.elapsedMs=elapsedMs;this.canaryPathDigest=canaryPathDigest.clone();this.rssBeforeKiB=rssBeforeKiB;this.rssAfterKiB=rssAfterKiB;this.decodeNs=decodeNs;
        }
    }
    static Result decode(Context context,int format,byte[] encoded,long generation,LongSupplier current,long timeoutMs) throws IOException {
        if(Looper.myLooper()==Looper.getMainLooper())throw new IOException("Decoder broker cannot block UI");
        if(encoded==null||encoded.length<1||encoded.length>DecodeWire.MAX_INPUT||format<1||format>3||
            generation<1||current.getAsLong()!=generation||timeoutMs<1||timeoutMs>DecodeWire.DEADLINE_MS)
            throw new IOException("Decoder request refused");
        Context app=context.getApplicationContext();
        if(app==null)throw new IOException("Decoder context unavailable");
        if(!ACTIVE.compareAndSet(false,true))throw new IOException("Decoder busy");
        long started=SystemClock.elapsedRealtime(),deadline=started+timeoutMs;
        CountDownLatch bound=new CountDownLatch(1);
        AtomicReference<IBinder> binder=new AtomicReference<>();
        AtomicBoolean disconnected=new AtomicBoolean();
        ServiceConnection link=new ServiceConnection(){
            @Override public void onServiceConnected(ComponentName name,IBinder service){binder.set(service);bound.countDown();}
            @Override public void onServiceDisconnected(ComponentName name){disconnected.set(true);bound.countDown();}
            @Override public void onBindingDied(ComponentName name){disconnected.set(true);bound.countDown();}
            @Override public void onNullBinding(ComponentName name){disconnected.set(true);bound.countDown();}
        };
        ParcelFileDescriptor[] input=null,output=null;
        boolean registered=false;
        IBinder service=null;
        CountDownLatch died=new CountDownLatch(1);
        IBinder.DeathRecipient death=()->died.countDown();
        try{
            registered=app.bindService(new Intent(app,DecodeService.class),link,Context.BIND_AUTO_CREATE);
            if(!registered||!bound.await(Math.max(1,deadline-SystemClock.elapsedRealtime()),TimeUnit.MILLISECONDS)||binder.get()==null||disconnected.get())
                throw new IOException("Isolated decoder unavailable/deadline");
            if(SystemClock.elapsedRealtime()>=deadline)throw new IOException("Decoder deadline");
            if(current.getAsLong()!=generation)throw new IOException("Stale decoder request");
            service=binder.get();service.linkToDeath(death,0);
            byte[] immutableEncoded=encoded.clone();
            // Binder sends only scalar metadata and two descriptors. Encoded
            // bodies and RGBA pixels travel on bounded nonblocking pipes.
            input=ParcelFileDescriptor.createPipe();output=ParcelFileDescriptor.createPipe();
            DecodeWire.nonblocking(input[1]);DecodeWire.nonblocking(output[0]);
            long token=RANDOM.nextLong();if(token==0)token=1;
            Bundle data=new Bundle();data.putParcelable("input",input[0]);data.putParcelable("output",output[1]);
            data.putInt("count",immutableEncoded.length);data.putInt("format",format);
            data.putLong("token",token);data.putLong("generation",generation);data.putLong("deadline",deadline);
            Message m=Message.obtain(null,DecodeWire.REQUEST);m.setData(data);
            new Messenger(service).send(m);
            DecodeWire.close(input[0]);input[0]=null;
            DecodeWire.close(output[1]);output[1]=null;
            DecodeWire.write(input[1],immutableEncoded,deadline);
            DecodeWire.close(input[1]);input[1]=null;
            byte[] header=DecodeWire.read(output[0],DecodeWire.HEADER,DecodeWire.HEADER,deadline);
            ByteBuffer h=ByteBuffer.wrap(header).order(ByteOrder.LITTLE_ENDIAN);
            if(h.getInt()!=DecodeWire.MAGIC||h.getInt()!=3||h.getLong()!=token||h.getLong()!=generation)
                throw new IOException("Stale or malformed decoder result");
            int uid=h.getInt(),flags=h.getInt(),status=h.getInt(),size=h.getInt();
            byte[] pathDigest=new byte[32];h.get(pathDigest);
            long rssBefore=h.getLong(),rssAfter=h.getLong(),decodeNs=h.getLong();
            if(rssBefore<=0||rssAfter<rssBefore||decodeNs<0||decodeNs>DecodeWire.DEADLINE_MS*1000000L)throw new IOException("Malformed decoder resource observation");
            if(uid<=0||uid==Process.myUid()||(flags&~127)!=0||Integer.bitCount(flags&DecodeWire.CANARY_MASK)!=1||(flags&DecodeWire.INTERNET_DENIED)==0||
                (Build.VERSION.SDK_INT>=28&&(flags&DecodeWire.OS_ISOLATED)==0))
                throw new IOException("Decoder isolation not established");
            if((flags&DecodeWire.CANARY_OPENED)!=0)throw new IOException("Decoder actually opened private fixture");
            if((flags&DecodeWire.CANARY_OTHER)!=0)throw new IOException("Decoder private fixture status unproven");
            byte[] expectedPath=DecodeWire.canaryPathDigest(DecodeWire.fixedCanary(app.getApplicationInfo().dataDir));
            if(!DecodeWire.fixtureDenied(expectedPath,pathDigest,flags))throw new IOException("Decoder private fixture path identity mismatch");
            if(status==DecodeWire.REJECTED&&size==0){DecodeWire.eof(output[0],deadline);if(!died.await(Math.max(1,deadline-SystemClock.elapsedRealtime()),TimeUnit.MILLISECONDS))throw new IOException("Decoder did not retire");throw new IOException("Raster rejected");}
            if(status!=DecodeWire.OK||size<20||size>DecodeWire.MAX_OUTPUT)throw new IOException("Malformed decoder output");
            DecodeWire.PixelFrame frame=new DecodeWire.PixelFrame(DecodeWire.read(output[0],size,DecodeWire.MAX_OUTPUT,deadline));
            DecodeWire.eof(output[0],deadline);
            if(!died.await(Math.max(1,deadline-SystemClock.elapsedRealtime()),TimeUnit.MILLISECONDS))throw new IOException("Decoder did not retire");
            if(current.getAsLong()!=generation||SystemClock.elapsedRealtime()>=deadline)throw new IOException("Stale decoder result");
            return new Result(frame,uid,flags,immutableEncoded.length,SystemClock.elapsedRealtime()-started,pathDigest,rssBefore,rssAfter,decodeNs);
        }catch(InterruptedException e){Thread.currentThread().interrupt();throw new IOException("Decoder cancelled");}
        catch(RemoteException e){throw new IOException("Isolated decoder died");}
        finally{
            if(input!=null)for(ParcelFileDescriptor fd:input)DecodeWire.close(fd);
            if(output!=null)for(ParcelFileDescriptor fd:output)DecodeWire.close(fd);
            try{if(service!=null)try{service.unlinkToDeath(death,0);}catch(java.util.NoSuchElementException ignored){} if(registered)app.unbindService(link);}finally{ACTIVE.set(false);}
        }
    }
}
