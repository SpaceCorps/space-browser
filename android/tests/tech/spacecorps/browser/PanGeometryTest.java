package tech.spacecorps.browser;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;

public final class PanGeometryTest {
    private static void check(boolean valid){if(!valid)throw new AssertionError("pan invariant");}
    private static ByteBuffer header(int version,int width,int height,int pageWidth,int pageHeight){
        ByteBuffer b=ByteBuffer.allocate(44).order(ByteOrder.LITTLE_ENDIAN);
        for(int word:new int[]{PaintHeader.MAGIC,version,4,width,height,pageHeight,1,1,0,pageWidth,0x1234})b.putInt(word);
        b.flip();return b;
    }
    private static void reject(ByteBuffer b,int w,int h){try{new PaintHeader(b,4,w,h,4096,256);throw new AssertionError("accepted invalid header");}catch(IllegalArgumentException expected){}}
    public static void main(String[] args){
        ByteBuffer b=header(5,411,587,1200,2400);
        PaintHeader parsed=new PaintHeader(b,4,411,587,4096,256);
        check(parsed.width==411&&parsed.height==587&&parsed.pageWidth==1200&&parsed.pageHeight==2400&&b.position()==40&&b.getInt()==0x1234);
        reject(header(4,411,587,1200,2400),411,587);
        reject(header(5,411,587,410,2400),411,587);
        reject(header(5,411,587,32001,2400),411,587);
        reject(header(5,411,587,-1,2400),411,587);
        reject(header(5,411,587,1200,586),411,587);
        reject(header(5,411,587,1200,32001),411,587);
        reject(header(5,411,587,1200,2400),412,587);
        ByteBuffer shortHeader=header(5,411,587,1200,2400);shortHeader.limit(39);reject(shortHeader,411,587);
        PanPosition saved=new PanPosition(830,1750);
        PanPosition restored=saved.clamp(1200,2400,411,587);check(restored.x==789&&restored.y==1750);
        restored=saved.clamp(411,587,411,587);check(restored.x==0&&restored.y==0);
        restored=saved.clamp(1000,1000,620,600);check(restored.x==380&&restored.y==400);
        restored=new PanPosition(Integer.MAX_VALUE,Integer.MAX_VALUE).clamp(32000,32000,160,64);check(restored.x==31840&&restored.y==31936);
        restored=new PanPosition(-1,-1).clamp(1200,2400,411,587);check(restored.x==0&&restored.y==0);
        check(PanPosition.ORIGIN.clamp(1200,2400,411,587).x==0);
        TapGesture tap=new TapGesture();
        tap.begin(3,7,1,100,100,300,50,42);tap.sample(3,7,1,104,97,300,50,8);
        check(tap.finish(3,7,1,100,100,300,50,8,42));
        check(!tap.finish(3,7,1,100,100,300,50,8,42));
        // Historical/ordinary MOVE excursion then return cannot activate.
        tap.begin(3,7,1,100,100,300,50,42);tap.sample(3,7,1,109,100,300,50,8);tap.sample(3,7,1,100,100,300,50,8);
        check(!tap.finish(3,7,1,100,100,300,50,8,42));
        // Second pointer or pointer replacement makes a fresh DOWN necessary.
        tap.begin(3,7,1,100,100,300,50,42);tap.sample(3,7,2,100,100,300,50,8);
        check(!tap.finish(3,7,1,100,100,300,50,8,42));
        tap.begin(3,7,1,100,100,300,50,42);tap.cancel();check(!tap.finish(3,7,1,100,100,300,50,8,42));
        tap.begin(3,7,1,100,100,300,50,42);check(!tap.finish(3,8,1,100,100,300,50,8,42));
        tap.begin(3,7,1,100,100,300,50,42);tap.sample(3,7,1,100,100,301,50,8);check(!tap.finish(3,7,1,100,100,300,50,8,42));
        tap.begin(3,7,1,100,100,300,50,42);check(!tap.finish(4,7,1,100,100,300,50,8,42));
        tap.begin(3,7,1,100,100,300,50,42);check(!tap.finish(3,7,1,Float.NaN,100,300,50,8,42));
        tap.begin(3,7,2,100,100,300,50,42);check(!tap.finish(3,7,1,100,100,300,50,8,42));
        tap.begin(3,7,1,100,100,300,50,42);check(!tap.finish(3,7,1,100,100,300,50,8,43));
        tap.begin(3,7,1,100,100,300,50,0);check(!tap.finish(3,7,1,100,100,300,50,8,42));
        System.out.println("PASS: v5 exact viewport/bounded dimensions, malformed/old packets, two-axis history clamp/resize and single-pointer stale/drag/cancel guards");
    }
}
