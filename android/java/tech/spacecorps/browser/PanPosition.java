package tech.spacecorps.browser;

/** Immutable host scroll coordinates in physical pixels, never a CSS viewport. */
final class PanPosition {
    static final PanPosition ORIGIN=new PanPosition(0,0);
    final int x,y;
    PanPosition(int x,int y){this.x=Math.max(0,x);this.y=Math.max(0,y);}
    private static int axis(int offset,int content,int viewport){
        if(content<=0||viewport<=0||content<=viewport)return 0;
        return Math.min(offset,content-viewport);
    }
    PanPosition clamp(int contentWidth,int contentHeight,int viewportWidth,int viewportHeight){
        return new PanPosition(axis(x,contentWidth,viewportWidth),axis(y,contentHeight,viewportHeight));
    }
}
