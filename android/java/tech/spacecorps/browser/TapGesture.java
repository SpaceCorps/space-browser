package tech.spacecorps.browser;

/** A single-pointer, exact-frame tap candidate. A canceled gesture stays canceled. */
final class TapGesture {
    static final int MAX_HISTORY=64;
    private boolean active;
    private int token,pointer,panX,panY,destination;
    private float downX,downY;
    void cancel(){active=false;}
    void begin(int token,int pointer,int count,float x,float y,int sx,int sy,int destination){
        active=destination>0&&count==1&&pointer>=0&&Float.isFinite(x)&&Float.isFinite(y);
        this.token=token;this.pointer=pointer;this.destination=destination;downX=x;downY=y;panX=sx;panY=sy;
    }
    void sample(int token,int pointer,int count,float x,float y,int sx,int sy,float slop){
        if(!active)return;
        if(count!=1||pointer!=this.pointer||token!=this.token||sx!=panX||sy!=panY||!Float.isFinite(x)||!Float.isFinite(y)||!Float.isFinite(slop)||slop<0||Math.abs(x-downX)>slop||Math.abs(y-downY)>slop)cancel();
    }
    boolean finish(int token,int pointer,int count,float x,float y,int sx,int sy,float slop,int destination){
        sample(token,pointer,count,x,y,sx,sy,slop);boolean result=active&&destination>0&&destination==this.destination;cancel();return result;
    }
}
