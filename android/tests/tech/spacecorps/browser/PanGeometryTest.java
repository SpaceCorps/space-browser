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
        check(parsed.version==5&&parsed.width==411&&parsed.height==587&&parsed.pageWidth==1200&&parsed.pageHeight==2400&&b.position()==40&&b.getInt()==0x1234);
        PaintHeader current=new PaintHeader(header(6,411,587,1200,2400),4,411,587,4096,256);
        check(current.version==6);
        reject(header(4,411,587,1200,2400),411,587);
        check(new PaintHeader(header(7,411,587,1200,2400),4,411,587,4096,256).version==7);
        reject(header(8,411,587,1200,2400),411,587);
        ByteBuffer legacy=ByteBuffer.wrap(new byte[]{47,97}).order(ByteOrder.LITTLE_ENDIAN);
        PaintHeader.ImageFit oldFit=PaintHeader.ImageFit.read(legacy,5,2,2048);
        check(oldFit.mode==0&&oldFit.x==500000&&oldFit.y==500000&&legacy.position()==0);
        ByteBuffer typed=ByteBuffer.allocate(14).order(ByteOrder.LITTLE_ENDIAN);
        typed.putInt(2).putInt(300000).putInt(450000).put((byte)47).put((byte)97).flip();
        PaintHeader.ImageFit fit=PaintHeader.ImageFit.read(typed,6,14,2048);
        check(fit.mode==2&&fit.x==300000&&fit.y==450000&&typed.position()==12&&typed.get()==47&&typed.get()==97);
        typed.rewind();
        PaintHeader.ImageFit v7Fit=PaintHeader.ImageFit.read(typed,7,14,2048);
        check(v7Fit.mode==fit.mode&&v7Fit.x==fit.x&&v7Fit.y==fit.y&&typed.position()==12);
        ByteBuffer rounded=ByteBuffer.allocate(40).order(ByteOrder.LITTLE_ENDIAN);
        rounded.putInt(1).putInt(0);
        for(int radius:new int[]{2560,2560,0,0,1280,1280,1280,1280})rounded.putInt(radius);
        rounded.flip();
        check(PaintHeader.RoundedFill.count(rounded,1)==1&&rounded.getInt()==0);
        float[] radii=PaintHeader.RoundedFill.radii(rounded,20,20);
        check(radii[0]==10&&radii[1]==10&&radii[2]==0&&radii[4]==5&&!rounded.hasRemaining());
        for(int count:new int[]{0,-1,257,2}){
            ByteBuffer bad=ByteBuffer.allocate(40).order(ByteOrder.LITTLE_ENDIAN);
            bad.putInt(count).rewind();
            try{PaintHeader.RoundedFill.count(bad,1);throw new AssertionError("accepted invalid rounded count");}catch(IllegalArgumentException expected){}
        }
        for(int[] fields:new int[][]{
                {-1,1,1,1,1,1,1,1},{1,0,0,0,0,0,0,0},{0,0,0,0,0,0,0,0},
                {5121,1,0,0,0,0,0,0},{3000,3000,3000,3000,0,0,0,0},
                {0,0,3000,3000,3000,3000,0,0}}){
            ByteBuffer bad=ByteBuffer.allocate(32).order(ByteOrder.LITTLE_ENDIAN);
            for(int field:fields)bad.putInt(field);
            bad.flip();
            try{PaintHeader.RoundedFill.radii(bad,20,20);throw new AssertionError("accepted invalid rounded radius");}catch(IllegalArgumentException expected){}
        }
        for(int[] box:new int[][]{{2049,20},{1025,1025},{0,20}}){
            try{PaintHeader.RoundedFill.radii(ByteBuffer.allocate(32).order(ByteOrder.LITTLE_ENDIAN),box[0],box[1]);throw new AssertionError("accepted oversized rounded box");}catch(IllegalArgumentException expected){}
        }
        try{PaintHeader.RoundedFill.radii(ByteBuffer.allocate(31).order(ByteOrder.LITTLE_ENDIAN),20,20);throw new AssertionError("accepted truncated radius");}catch(IllegalArgumentException expected){}
        for(int[] fields:new int[][]{{3,0,0},{1,-1,0},{1,0,1000001}}){
            ByteBuffer bad=ByteBuffer.allocate(13).order(ByteOrder.LITTLE_ENDIAN);
            bad.putInt(fields[0]).putInt(fields[1]).putInt(fields[2]).put((byte)47).flip();
            try{PaintHeader.ImageFit.read(bad,6,13,2048);throw new AssertionError("accepted invalid mapping");}catch(IllegalArgumentException expected){}
        }
        try{PaintHeader.ImageFit.read(ByteBuffer.allocate(12).order(ByteOrder.LITTLE_ENDIAN),6,12,2048);throw new AssertionError("accepted empty URL");}catch(IllegalArgumentException expected){}
        try{PaintHeader.ImageFit.read(ByteBuffer.allocate(12).order(ByteOrder.LITTLE_ENDIAN),6,13,2048);throw new AssertionError("accepted truncated mapping");}catch(IllegalArgumentException expected){}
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
        System.out.println("PASS: v5/v6/v7 viewport, typed image and rounded wire, malformed/old packets, two-axis history clamp/resize and single-pointer stale/drag/cancel guards");
    }
}
