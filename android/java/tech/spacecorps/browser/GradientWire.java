package tech.spacecorps.browser;

import java.nio.ByteBuffer;

/** Pure bounded v4 gradient descriptor parser. No shader or platform authority. */
final class GradientWire {
    static final int MAX_STOPS=8, MAX_DESCRIPTOR=36+MAX_STOPS*8, MAX_TEXT=4096, MAX_COMMANDS=256;
    private GradientWire(){}
    static final class Ramp {
        final float x1,y1,x2,y2;
        final int[] colors;
        final float[] offsets;
        final int textBytes;
        Ramp(double x1,double y1,double x2,double y2,int[] colors,float[] offsets,int textBytes){
            this.x1=(float)x1;this.y1=(float)y1;this.x2=(float)x2;this.y2=(float)y2;this.colors=colors;this.offsets=offsets;this.textBytes=textBytes;
        }
    }
    static Ramp parse(ByteBuffer bytes,int length,int extent){
        if(length<36+16+1||length>MAX_DESCRIPTOR+MAX_TEXT||length>bytes.remaining()||extent<1||extent>32000)throw new IllegalArgumentException("Invalid gradient descriptor");
        double x1=bytes.getDouble(),y1=bytes.getDouble(),x2=bytes.getDouble(),y2=bytes.getDouble();
        for(double v:new double[]{x1,y1,x2,y2})if(!Double.isFinite(v)||Math.abs(v)>extent*3.0)throw new IllegalArgumentException("Gradient endpoint limit");
        if(Math.hypot(x2-x1,y2-y1)<1.0)throw new IllegalArgumentException("Degenerate gradient");
        int stops=bytes.getInt();if(stops<2||stops>MAX_STOPS||length<=36+stops*8)throw new IllegalArgumentException("Gradient stop count");
        int[] colors=new int[stops];float[] offsets=new float[stops];int previous=-1;
        for(int i=0;i<stops;i++){
            int offset=bytes.getInt(),argb=bytes.getInt();
            if(offset<previous||offset<0||offset>100000||(argb>>>24)!=255)throw new IllegalArgumentException("Invalid gradient stop");
            previous=offset;offsets[i]=offset/100000f;colors[i]=argb;
        }
        int textLength=length-36-stops*8;
        if(textLength>MAX_TEXT)throw new IllegalArgumentException("Gradient text limit");
        return new Ramp(x1,y1,x2,y2,colors,offsets,textLength);
    }
}
