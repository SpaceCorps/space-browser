package tech.spacecorps.browser;

import android.app.Instrumentation;
import android.content.Context;
import android.content.ComponentName;
import android.content.Intent;
import android.content.ServiceConnection;
import android.os.Bundle;
import android.os.Process;
import android.os.IBinder;
import android.os.Message;
import android.os.Messenger;
import android.os.ParcelFileDescriptor;
import android.os.SystemClock;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.atomic.AtomicReference;
import java.io.File;
import java.io.FileOutputStream;
import java.io.FileInputStream;
import java.io.IOException;
import java.util.Arrays;
import java.util.concurrent.atomic.AtomicInteger;

/** Separate emulator-only fixture APK. No production debug entry point. */
public final class DecoderInstrumentation extends Instrumentation {
    private static final byte[] PNG={(byte)137,(byte)80,(byte)78,(byte)71,(byte)13,(byte)10,(byte)26,(byte)10,(byte)0,(byte)0,(byte)0,(byte)13,(byte)73,(byte)72,(byte)68,(byte)82,(byte)0,(byte)0,(byte)0,(byte)1,(byte)0,(byte)0,(byte)0,(byte)1,(byte)8,(byte)2,(byte)0,(byte)0,(byte)0,(byte)144,(byte)119,(byte)83,(byte)222,(byte)0,(byte)0,(byte)0,(byte)12,(byte)73,(byte)68,(byte)65,(byte)84,(byte)120,(byte)156,(byte)99,(byte)248,(byte)207,(byte)192,(byte)0,(byte)0,(byte)3,(byte)1,(byte)1,(byte)0,(byte)201,(byte)254,(byte)146,(byte)239,(byte)0,(byte)0,(byte)0,(byte)0,(byte)73,(byte)69,(byte)78,(byte)68,(byte)174,(byte)66,(byte)96,(byte)130};
    private static final byte[] WIDE={(byte)137,(byte)80,(byte)78,(byte)71,(byte)13,(byte)10,(byte)26,(byte)10,(byte)0,(byte)0,(byte)0,(byte)13,(byte)73,(byte)72,(byte)68,(byte)82,(byte)0,(byte)0,(byte)2,(byte)1,(byte)0,(byte)0,(byte)0,(byte)1,(byte)8,(byte)2,(byte)0,(byte)0,(byte)0,(byte)200,(byte)27,(byte)234,(byte)31,(byte)0,(byte)0,(byte)0,(byte)22,(byte)73,(byte)68,(byte)65,(byte)84,(byte)120,(byte)156,(byte)99,(byte)248,(byte)207,(byte)192,(byte)48,(byte)138,(byte)70,(byte)209,(byte)40,(byte)26,(byte)69,(byte)163,(byte)104,(byte)100,(byte)34,(byte)0,(byte)90,(byte)46,(byte)255,(byte)15,(byte)9,(byte)30,(byte)215,(byte)71,(byte)0,(byte)0,(byte)0,(byte)0,(byte)73,(byte)69,(byte)78,(byte)68,(byte)174,(byte)66,(byte)96,(byte)130};
    @Override public void onCreate(Bundle args){super.onCreate(args);start();}
    private static void require(boolean value,String what){if(!value)throw new AssertionError(what);}
    private static void denied(Throwing call,String reason)throws Exception{
        try{call.run();throw new AssertionError("Unexpected decoder success");}
        catch(IOException e){require(e.getMessage().contains(reason),"Unexpected refusal: "+e.getMessage());}
    }
    private interface Throwing {void run()throws Exception;}
    private static void stalledWorker(Context c)throws Exception {
        CountDownLatch bound=new CountDownLatch(1),dead=new CountDownLatch(1);
        AtomicReference<IBinder> binder=new AtomicReference<>();
        ServiceConnection link=new ServiceConnection(){
            @Override public void onServiceConnected(ComponentName n,IBinder b){binder.set(b);bound.countDown();}
            @Override public void onServiceDisconnected(ComponentName n){}
        };
        ParcelFileDescriptor[] input=null,output=null;
        boolean registered=false;
        try{
            registered=c.bindService(new Intent(c,DecodeService.class),link,Context.BIND_AUTO_CREATE);
            require(registered&&bound.await(5,TimeUnit.SECONDS)&&binder.get()!=null,"Stalled fixture bind failed");
            binder.get().linkToDeath(()->dead.countDown(),0);
            input=ParcelFileDescriptor.createPipe();output=ParcelFileDescriptor.createPipe();
            DecodeWire.nonblocking(output[0]);
            Bundle data=new Bundle();data.putParcelable("input",input[0]);data.putParcelable("output",output[1]);
            data.putInt("count",1);data.putInt("format",1);data.putLong("token",123);
            data.putLong("generation",10);data.putLong("deadline",SystemClock.elapsedRealtime()+1500);
            Message m=Message.obtain(null,DecodeWire.REQUEST);m.setData(data);new Messenger(binder.get()).send(m);
            DecodeWire.close(input[0]);input[0]=null;DecodeWire.close(output[1]);output[1]=null;
            // Keep the write endpoint open but send no byte. Deadline must kill
            // the isolated worker, closing its reply even without a complete request.
            final ParcelFileDescriptor reply=output[0];
            denied(()->DecodeWire.read(reply,DecodeWire.HEADER,DecodeWire.HEADER,SystemClock.elapsedRealtime()+6000),"truncated");
            require(dead.await(6,TimeUnit.SECONDS),"Stalled worker did not retire");
        }finally{
            if(input!=null)for(ParcelFileDescriptor fd:input)DecodeWire.close(fd);
            if(output!=null)for(ParcelFileDescriptor fd:output)DecodeWire.close(fd);
            if(registered)c.unbindService(link);
        }
    }
    @Override public void onStart(){
        Bundle out=new Bundle(); File canary=null; boolean created=false;
        try{
            Context c=getTargetContext();
            canary=DecodeWire.fixedCanary(c.getApplicationInfo().dataDir);
            require(canary.getCanonicalFile().equals(new File(c.getFilesDir(),DecodeWire.CANARY).getCanonicalFile()),"Host fixture path identity mismatch");
            require(canary.createNewFile(),"Canary already existed");created=true;
            try(FileOutputStream file=new FileOutputStream(canary)){file.write(new byte[]{1,2,3});}
            // Independently prove the exact pathname is reachable and refers
            // to the private fixture in the host's mount namespace.
            try(FileInputStream file=new FileInputStream(canary)){require(file.read()==1&&file.read()==2&&file.read()==3&&file.read()==-1,"Host fixture identity/content mismatch");}
            byte[] expectedPath=DecodeWire.canaryPathDigest(canary);
            byte[] wrongPath=expectedPath.clone();wrongPath[0]^=1;
            require(!DecodeWire.fixtureDenied(expectedPath,wrongPath,DecodeWire.CANARY_NOT_VISIBLE),"Mismatched fixture identity accepted");
            require(!DecodeWire.fixtureDenied(expectedPath,expectedPath,DecodeWire.CANARY_OPENED),"Actual open accepted");
            require(!DecodeWire.fixtureDenied(expectedPath,expectedPath,DecodeWire.CANARY_OTHER),"Unknown storage failure accepted");
            require(!DecodeWire.fixtureDenied(expectedPath,expectedPath,DecodeWire.CANARY_NOT_VISIBLE|DecodeWire.CANARY_OPENED),"Conflicting storage evidence accepted");
            // Capture an independently witnessed isolated process even if a
            // later decoded result fails the storage boundary assertions.
            stalledWorker(c);
            DecodeBroker.Result first=DecodeBroker.decode(c,1,PNG,1,()->1,6000);
            require(first.workerUid!=Process.myUid(),"Decoder not isolated UID");
            require((first.flags&DecodeWire.INTERNET_DENIED)!=0,"Decoder INTERNET granted");
            require(Arrays.equals(expectedPath,first.canaryPathDigest),"Worker private fixture path identity mismatch");
            require(DecodeWire.fixtureDenied(expectedPath,first.canaryPathDigest,first.flags),"Decoder private fixture denial unproven");
            String canaryOutcome=(first.flags&DecodeWire.PRIVATE_CANARY_DENIED)!=0?"access-denied":"not-visible-in-isolated-mount";
            require(first.frame.width==1&&first.frame.height==1&&Arrays.equals(first.frame.rgba,new byte[]{(byte)255,0,0,(byte)255}),"Wrong actual Rust pixels");
            require(first.encodedBytes==PNG.length&&first.decodedBytes==4&&first.pipeBytes==PNG.length+DecodeWire.HEADER+12&&first.elapsedMs>=0&&first.elapsedMs<=6000,"Incorrect decode accounting");
            denied(()->DecodeBroker.decode(c,1,Arrays.copyOf(PNG,35),2,()->2,6000),"Raster rejected");
            denied(()->DecodeBroker.decode(c,2,PNG,3,()->3,6000),"Raster rejected");
            denied(()->DecodeBroker.decode(c,1,WIDE,9,()->9,6000),"Raster rejected");
            denied(()->new DecodeWire.PixelFrame(new byte[12]),"Invalid RGBA dimensions");
            denied(()->DecodeBroker.decode(c,1,new byte[DecodeWire.MAX_INPUT+1],4,()->4,6000),"request refused");
            AtomicInteger calls=new AtomicInteger();
            denied(()->DecodeBroker.decode(c,1,PNG,5,()->calls.incrementAndGet()<=2?5:6,6000),"Stale decoder result");
            denied(()->DecodeBroker.decode(c,1,PNG,7,()->7,1),"deadline");
            // A subsequent real decode proves broker and process lifecycle recover
            // after timeout, retired worker process, malformed and stale requests.
            DecodeBroker.Result again=DecodeBroker.decode(c,1,PNG,8,()->8,6000);
            require(again.workerUid!=Process.myUid()&&Arrays.equals(again.frame.rgba,first.frame.rgba),"Decoder recovery failed");
            require(canary.isFile()&&canary.length()==3,"Private canary changed");
            try(FileInputStream file=new FileInputStream(canary)){require(file.read()==1&&file.read()==2&&file.read()==3&&file.read()==-1,"Host fixture content changed");}
            out.putString("stream","PASS: isolated UID, denied INTERNET/private fixture, exact Rust RGBA, malformed/MIME/limit/stale/deadline rejection, worker death and recovery; socketDenied="+((first.flags&DecodeWire.INET_SOCKET_DENIED)!=0)+", canary="+canaryOutcome+", encoded="+first.encodedBytes+", retainedRgba="+first.decodedBytes+", pipeBytes="+first.pipeBytes+", wallMs="+first.elapsedMs);
            finish(-1,out);
        }catch(Throwable failure){
            out.putString("stream","FAIL: "+failure.getClass().getName()+": "+failure.getMessage());finish(1,out);
        }finally{if(created&&canary!=null)canary.delete();}
    }
}
