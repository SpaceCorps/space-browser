package tech.spacecorps.browser;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;

/** Bounded v5/v6 paint dimensions; neither page extent changes the CSS viewport. */
final class PaintHeader {
    static final int MAGIC=0x53424131, LEGACY_VERSION=5, VERSION=6, BYTES=40, MAX_EXTENT=32000;
    final int version,page,width,height,pageWidth,pageHeight,count,linkCount,flags;
    PaintHeader(ByteBuffer bytes,int expectedPage,int expectedWidth,int expectedHeight,int maxCommands,int maxLinks){
        if(bytes.order()!=ByteOrder.LITTLE_ENDIAN||bytes.remaining()<BYTES||bytes.getInt()!=MAGIC)throw new IllegalArgumentException("Unsupported paint packet");
        version=bytes.getInt();
        if(version!=LEGACY_VERSION&&version!=VERSION)throw new IllegalArgumentException("Unsupported paint packet");
        page=bytes.getInt();width=bytes.getInt();height=bytes.getInt();pageHeight=bytes.getInt();count=bytes.getInt();linkCount=bytes.getInt();flags=bytes.getInt();pageWidth=bytes.getInt();
        if(page!=expectedPage||width!=expectedWidth||height!=expectedHeight||width<160||width>1600||height<64||height>1600||pageWidth<width||pageWidth>MAX_EXTENT||pageHeight<height||pageHeight>MAX_EXTENT||count<1||count>maxCommands||linkCount<0||linkCount>maxLinks||(flags&~127)!=0)throw new IllegalArgumentException("Invalid paint header");
    }
    /** v6 has three little-endian words preceding the inert URL. v5 has none. */
    static final class ImageFit {
        static final int FILL=0,CONTAIN=1,COVER=2,BYTES=12,SCALE=1000000;
        final int mode,x,y;
        private ImageFit(int mode,int x,int y){this.mode=mode;this.x=x;this.y=y;}
        static ImageFit read(ByteBuffer bytes,int version,int length,int maxUrl){
            if(bytes.order()!=ByteOrder.LITTLE_ENDIAN||length<=0||length>bytes.remaining()
                    ||(version!=LEGACY_VERSION&&version!=VERSION))throw new IllegalArgumentException("Invalid image packet");
            int extra=version==VERSION?BYTES:0;
            if(length<=extra||length-extra>maxUrl)throw new IllegalArgumentException("Invalid image URL length");
            if(version==LEGACY_VERSION)return new ImageFit(FILL,SCALE/2,SCALE/2);
            int mode=bytes.getInt(),x=bytes.getInt(),y=bytes.getInt();
            if(mode<FILL||mode>COVER||x<0||x>SCALE||y<0||y>SCALE)throw new IllegalArgumentException("Invalid raster mapping");
            return new ImageFit(mode,x,y);
        }
    }
}
