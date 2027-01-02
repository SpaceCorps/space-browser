package tech.spacecorps.browser;

import android.app.Instrumentation;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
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
import java.io.InputStream;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.util.Arrays;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.security.MessageDigest;
import java.util.concurrent.atomic.AtomicInteger;

/** Separate emulator-only fixture APK. No production debug entry point. */
public final class DecoderInstrumentation extends Instrumentation {
    private static final byte[] PNG={(byte)137,(byte)80,(byte)78,(byte)71,(byte)13,(byte)10,(byte)26,(byte)10,(byte)0,(byte)0,(byte)0,(byte)13,(byte)73,(byte)72,(byte)68,(byte)82,(byte)0,(byte)0,(byte)0,(byte)1,(byte)0,(byte)0,(byte)0,(byte)1,(byte)8,(byte)2,(byte)0,(byte)0,(byte)0,(byte)144,(byte)119,(byte)83,(byte)222,(byte)0,(byte)0,(byte)0,(byte)12,(byte)73,(byte)68,(byte)65,(byte)84,(byte)120,(byte)156,(byte)99,(byte)248,(byte)207,(byte)192,(byte)0,(byte)0,(byte)3,(byte)1,(byte)1,(byte)0,(byte)201,(byte)254,(byte)146,(byte)239,(byte)0,(byte)0,(byte)0,(byte)0,(byte)73,(byte)69,(byte)78,(byte)68,(byte)174,(byte)66,(byte)96,(byte)130};
    private static byte[] asset(Context context,String name)throws IOException{
        try(InputStream in=context.getAssets().open(name);ByteArrayOutputStream out=new ByteArrayOutputStream()){
            byte[] buf=new byte[8192];
            for(int n;(n=in.read(buf))!=-1;){
                if(n>DecodeWire.MAX_INPUT-out.size())throw new IOException("Fixture encoded limit");
                out.write(buf,0,n);
            }
            return out.toByteArray();
        }
    }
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
    /** Host Canvas proof with a fixed synthetic bitmap; no resource access. */
    private static NativePage.Command imageCommand(int version,int mode,int px,int py){
        byte[] url=new byte[]{47,97};
        int extra=version>=6?12:0,rounded=version==7?76:0;
        ByteBuffer packet=ByteBuffer.allocate(40+36+extra+url.length+rounded).order(ByteOrder.LITTLE_ENDIAN);
        for(int word:new int[]{PaintHeader.MAGIC,version,4,411,587,587,version==7?2:1,0,0,411,
                4,10,10,8,4,0xffcbd5e1,0,0,extra+url.length})packet.putInt(word);
        if(version>=6)packet.putInt(mode).putInt(px).putInt(py);
        packet.put(url);
        if(version==7){
            for(int word:new int[]{1,25,25,4,4,Color.RED,0,0,0,1,1})packet.putInt(word);
            for(int i=0;i<8;i++)packet.putInt(512);
        }
        NativePage.Frame frame=new NativePage.Frame(packet.array(),4,411,587);
        require(frame.imageIndices.size()==1&&frame.imageIndices.get(0)==0,"Image candidate changed");
        NativePage.Command cmd=frame.commands.get(0);
        require(cmd.text.equals("/a")&&cmd.width==8&&cmd.height==4,"Image payload changed");
        return cmd;
    }
    private static void actualImageFit(){
        Bitmap source=Bitmap.createBitmap(2,2,Bitmap.Config.ARGB_8888);
        Bitmap target=Bitmap.createBitmap(32,32,Bitmap.Config.ARGB_8888);
        try{
            source.setPixels(new int[]{Color.RED,Color.RED,Color.BLUE,Color.BLUE},0,2,0,0,2,2);
            Canvas canvas=new Canvas(target);Paint paint=new Paint();paint.setFilterBitmap(true);
            for(int[] fixture:new int[][]{{5,0,0,0},{6,0,1000000,1000000},{6,1,500000,500000},{6,2,0,0},{6,2,0,1000000},{7,0,1000000,1000000},{7,1,500000,500000},{7,2,0,0},{7,2,0,1000000}}){
                NativePage.Command cmd=imageCommand(fixture[0],fixture[1],fixture[2],fixture[3]);
                NativePage.ImagePaint fitted=NativePage.ImagePaint.create(source,cmd.x,cmd.y,cmd.width,cmd.height,cmd.imageFit);
                canvas.drawColor(Color.WHITE);fitted.draw(canvas,paint);
                require(target.getPixel(9,10)==Color.WHITE&&target.getPixel(18,13)==Color.WHITE,"Fit escaped box");
                if(fixture[1]==1){
                    require(target.getPixel(11,10)==Color.WHITE&&target.getPixel(12,10)==Color.RED
                            &&target.getPixel(15,13)==Color.BLUE&&target.getPixel(16,13)==Color.WHITE,"Contain did not preserve real letterbox");
                }else if(fixture[1]==2){
                    int y=fixture[3]==0?10:13;
                    require(target.getPixel(10,y)==(fixture[3]==0?Color.RED:Color.BLUE),"Cover position did not select source");
                }else{
                    require(target.getPixel(10,10)==Color.RED&&target.getPixel(17,13)==Color.BLUE,"Legacy/default fill changed");
                }
            }
            NativePage.Command cmd=imageCommand(6,2,0,0);
            NativePage.ImagePaint fitted=NativePage.ImagePaint.create(source,cmd.x,cmd.y,cmd.width,cmd.height,cmd.imageFit);
            canvas.drawColor(Color.WHITE);int save=canvas.save();canvas.clipRect(13,10,15,12);fitted.draw(canvas,paint);canvas.restoreToCount(save);
            require(target.getPixel(13,10)==Color.RED&&target.getPixel(12,10)==Color.WHITE&&target.getPixel(15,10)==Color.WHITE,"Fit escaped caller clip");
            try{imageCommand(6,3,0,0);throw new AssertionError("Invalid mode accepted");}catch(IllegalArgumentException expected){}
            try{imageCommand(6,2,1000001,0);throw new AssertionError("Invalid position accepted");}catch(IllegalArgumentException expected){}
        }finally{target.recycle();source.recycle();}
    }
    private static byte[] roundedPacket(int version,int... indices){
        int extra=version==7?4+36*indices.length:0;
        ByteBuffer packet=ByteBuffer.allocate(40+72+extra).order(ByteOrder.LITTLE_ENDIAN);
        for(int word:new int[]{PaintHeader.MAGIC,version,4,411,587,587,2,0,0,411,
                1,10,10,20,20,0x80ff0000,0,0,0,1,40,10,20,20,Color.BLUE,0,0,0})packet.putInt(word);
        if(version==7){
            packet.putInt(indices.length);
            for(int index:indices){packet.putInt(index);for(int i=0;i<8;i++)packet.putInt(2560);}
        }
        return packet.array();
    }
    private static void rejectRounded(byte[] packet){
        try{new NativePage.Frame(packet,4,411,587);throw new AssertionError("Invalid rounded packet accepted");}
        catch(IllegalArgumentException expected){}
    }
    private static void actualRoundedFill(){
        Bitmap target=Bitmap.createBitmap(400,200,Bitmap.Config.ARGB_8888);
        try{
            Canvas canvas=new Canvas(target);Paint paint=NativePage.textPaint();
            // The same real Rust/JNI/Frame path used by the activity; no transport.
            String html="<style>body{margin:0}div{width:20px;height:20px}#round{background:red;border-radius:10px}#square{background:blue;border-radius:1rem}</style><div id=round></div><div id=square></div><p>Fixture</p>";
            NativePage.Frame actual=NativePage.layout(new SafeHttps.Document(
                    java.net.URI.create("https://example.test/rounded"),
                    html.getBytes(java.nio.charset.StandardCharsets.UTF_8),false,false),411,587);
            require(actual.roundedCount==1,"Actual Rust rounded metadata missing");
            int red=-1,blue=-1;
            for(int i=0;i<actual.commands.size();i++){
                NativePage.Command c=actual.commands.get(i);
                if(c.kind==1&&c.color==Color.RED)red=i;
                if(c.kind==1&&c.color==Color.BLUE)blue=i;
            }
            require(red>=0&&blue>=0,"Actual fill commands missing");
            for(float scale:new float[]{1f,1.5f}){
                canvas.drawColor(Color.WHITE);
                int save=canvas.save();canvas.scale(scale,scale);
                for(int index:new int[]{red,blue}){
                    NativePage.Command c=actual.commands.get(index);
                    require(c.width==20&&c.height==20&&c.contains(c.x,c.y),"Fill geometry or hit changed");
                    paint.setColor(c.color);actual.drawSolid(index,canvas,paint);
                }
                canvas.restoreToCount(save);
                NativePage.Command r=actual.commands.get(red),b=actual.commands.get(blue);
                require(target.getPixel((int)Math.ceil(r.x*scale),(int)Math.ceil(r.y*scale))==Color.WHITE
                        &&target.getPixel((int)((r.x+10)*scale),(int)((r.y+10)*scale))==Color.RED
                        &&target.getPixel((int)Math.ceil(b.x*scale),(int)Math.ceil(b.y*scale))==Color.BLUE,
                        "Actual rounded geometry or rectangular fallback pixels changed");
            }
            for(int version:new int[]{5,6,7}){
                NativePage.Frame frame=new NativePage.Frame(version==7?roundedPacket(7,0):roundedPacket(version),4,411,587);
                canvas.drawColor(Color.WHITE);paint.setColor(frame.commands.get(0).color);
                frame.drawSolid(0,canvas,paint);
                int center=target.getPixel(20,20);
                require(Color.red(center)==255&&Math.abs(Color.green(center)-127)<=1&&Math.abs(Color.blue(center)-127)<=1,"Rounded alpha changed");
                require(target.getPixel(10,10)==(version==7?Color.WHITE:center),"Legacy rectangular or v7 corner changed");
                canvas.drawColor(Color.WHITE);int save=canvas.save();canvas.clipRect(19,19,21,21);
                frame.drawSolid(0,canvas,paint);canvas.restoreToCount(save);
                require(target.getPixel(20,20)==center&&target.getPixel(18,20)==Color.WHITE&&target.getPixel(21,20)==Color.WHITE,"Rounded fill escaped caller clip");
            }
            for(int[] indices:new int[][]{{},{0,0},{1,0},{-1},{2}})rejectRounded(roundedPacket(7,indices));
            byte[] wrongKind=roundedPacket(7,0);
            ByteBuffer.wrap(wrongKind).order(ByteOrder.LITTLE_ENDIAN).putInt(40,3);rejectRounded(wrongKind);
            byte[] legacyTail=roundedPacket(7,0);
            ByteBuffer.wrap(legacyTail).order(ByteOrder.LITTLE_ENDIAN).putInt(4,6);rejectRounded(legacyTail);
            byte[] complete=roundedPacket(7,0);
            rejectRounded(Arrays.copyOf(complete,complete.length-1));
        }finally{target.recycle();}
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
            require(first.frame.sourceWidth==1&&first.frame.sourceHeight==1&&first.frame.width==1&&first.frame.height==1&&Arrays.equals(first.frame.rgba,new byte[]{(byte)255,0,0,(byte)255}),"Wrong actual Rust pixels");
            require(first.encodedBytes==PNG.length&&first.decodedBytes==4&&first.pipeBytes==PNG.length+DecodeWire.HEADER+20&&first.elapsedMs>=0&&first.elapsedMs<=6000,"Incorrect decode accounting");
            denied(()->DecodeBroker.decode(c,1,Arrays.copyOf(PNG,35),2,()->2,6000),"Raster rejected");
            denied(()->DecodeBroker.decode(c,2,PNG,3,()->3,6000),"Raster rejected");
            byte[] wide=asset(getContext(),"synthetic-over-width.png"),many=asset(getContext(),"synthetic-over-pixels.png");
            denied(()->DecodeBroker.decode(c,1,wide,9,()->9,6000),"Raster rejected");
            denied(()->DecodeBroker.decode(c,1,many,11,()->11,6000),"Raster rejected");
            denied(()->new DecodeWire.PixelFrame(new byte[20]),"Invalid RGBA dimensions");
            byte[] largeBytes=asset(getContext(),"synthetic-1180x760.webp");
            DecodeBroker.Result large=DecodeBroker.decode(c,3,largeBytes,12,()->12,6000);
            require(large.frame.sourceWidth==1180&&large.frame.sourceHeight==760&&large.frame.width==512&&large.frame.height==329,"Wrong bounded source scale");
            require(large.encodedBytes==largeBytes.length&&large.decodedBytes==512*329*4&&large.pipeBytes==largeBytes.length+DecodeWire.HEADER+16+large.decodedBytes,
                "Incorrect scaled byte accounting");
            require(large.rssBeforeKiB>0&&large.rssAfterKiB>=large.rssBeforeKiB&&large.decodeNs>0&&large.elapsedMs<=6000,"Invalid actual resource observation");
            require((large.frame.rgba[3]&255)==255&&(large.frame.rgba[large.frame.rgba.length-1]&255)==255&&
                !Arrays.equals(Arrays.copyOfRange(large.frame.rgba,0,4),Arrays.copyOfRange(large.frame.rgba,large.frame.rgba.length-4,large.frame.rgba.length)),
                "Invalid scaled real pixels");
            require(Arrays.equals(MessageDigest.getInstance("SHA-256").digest(large.frame.rgba),new byte[]{(byte)0xb3,(byte)0xb7,(byte)0xa5,(byte)0xa7,(byte)0x8c,(byte)0x2d,(byte)0x09,(byte)0x4f,(byte)0xed,(byte)0x66,(byte)0xb2,(byte)0x8b,(byte)0xbb,(byte)0x6b,(byte)0x00,(byte)0xbe,(byte)0x49,(byte)0xaa,(byte)0x21,(byte)0xa9,(byte)0x18,(byte)0x53,(byte)0x40,(byte)0xcd,(byte)0x7c,(byte)0x91,(byte)0xc9,(byte)0x3c,(byte)0xb5,(byte)0x06,(byte)0x5d,(byte)0xc7}),"Scaled synthetic pixel fingerprint changed");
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
            actualImageFit();
            actualRoundedFill();
            out.putString("stream","PASS: isolated UID, denied INTERNET/private fixture, exact Rust RGBA, malformed/MIME/limit/stale/deadline rejection, worker death and recovery; actual Android fitted Canvas v5/v6 pixels PASS; v7 image fit parity and actual Android Rust rounded Canvas pixels PASS; socketDenied="+((first.flags&DecodeWire.INET_SOCKET_DENIED)!=0)+", canary="+canaryOutcome+", encoded="+first.encodedBytes+", retainedRgba="+first.decodedBytes+", pipeBytes="+first.pipeBytes+", wallMs="+first.elapsedMs+", largeSource=1180x760, scaled=512x329, largeEncoded="+large.encodedBytes+
                ", largeRetainedRgba="+large.decodedBytes+", largePipeBytes="+large.pipeBytes+", workerPeakBeforeKiB="+large.rssBeforeKiB+
                ", workerPeakAfterKiB="+large.rssAfterKiB+", codecScaleNs="+large.decodeNs+", largeWallMs="+large.elapsedMs);
            finish(-1,out);
        }catch(Throwable failure){
            out.putString("stream","FAIL: "+failure.getClass().getName()+": "+failure.getMessage());finish(1,out);
        }finally{if(created&&canary!=null)canary.delete();}
    }
}
