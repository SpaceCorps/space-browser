package tech.spacecorps.browser;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;

/** Bounded v5/v6/v7 paint dimensions; neither page extent changes the CSS viewport. */
final class PaintHeader {
    static final int MAGIC=0x53424131, LEGACY_VERSION=5, IMAGE_FIT_VERSION=6, VERSION=7, BYTES=40, MAX_EXTENT=32000;
    final int version,page,width,height,pageWidth,pageHeight,count,linkCount,flags;
    PaintHeader(ByteBuffer bytes,int expectedPage,int expectedWidth,int expectedHeight,int maxCommands,int maxLinks){
        if(bytes.order()!=ByteOrder.LITTLE_ENDIAN||bytes.remaining()<BYTES||bytes.getInt()!=MAGIC)throw new IllegalArgumentException("Unsupported paint packet");
        version=bytes.getInt();
        if(!supported(version))throw new IllegalArgumentException("Unsupported paint packet");
        page=bytes.getInt();width=bytes.getInt();height=bytes.getInt();pageHeight=bytes.getInt();count=bytes.getInt();linkCount=bytes.getInt();flags=bytes.getInt();pageWidth=bytes.getInt();
        if(page!=expectedPage||width!=expectedWidth||height!=expectedHeight||width<160||width>1600||height<64||height>1600||pageWidth<width||pageWidth>MAX_EXTENT||pageHeight<height||pageHeight>MAX_EXTENT||count<1||count>maxCommands||linkCount<0||linkCount>maxLinks||(flags&~127)!=0)throw new IllegalArgumentException("Invalid paint header");
    }
    static boolean supported(int version){return version==LEGACY_VERSION||version==IMAGE_FIT_VERSION||version==VERSION;}
    /** v6/v7 have three little-endian words preceding the inert URL. v5 has none. */
    static final class ImageFit {
        static final int FILL=0,CONTAIN=1,COVER=2,BYTES=12,SCALE=1000000;
        final int mode,x,y;
        private ImageFit(int mode,int x,int y){this.mode=mode;this.x=x;this.y=y;}
        static ImageFit read(ByteBuffer bytes,int version,int length,int maxUrl){
            if(bytes.order()!=ByteOrder.LITTLE_ENDIAN||length<=0||length>bytes.remaining()
                    ||!supported(version))throw new IllegalArgumentException("Invalid image packet");
            int extra=version>=IMAGE_FIT_VERSION?BYTES:0;
            if(length<=extra||length-extra>maxUrl)throw new IllegalArgumentException("Invalid image URL length");
            if(version==LEGACY_VERSION)return new ImageFit(FILL,SCALE/2,SCALE/2);
            int mode=bytes.getInt(),x=bytes.getInt(),y=bytes.getInt();
            if(mode<FILL||mode>COVER||x<0||x>SCALE||y<0||y>SCALE)throw new IllegalArgumentException("Invalid raster mapping");
            return new ImageFit(mode,x,y);
        }
    }
    /** v7 optional paint-only rows follow the complete v6 link table. */
    static final class RoundedFill {
        static final int MAX_ROWS=256, ENTRY_BYTES=36, SUBPIXELS=256, MAX_AXIS=2048, MAX_AREA=1024*1024;
        static int count(ByteBuffer bytes,int commands){
            if(bytes.order()!=ByteOrder.LITTLE_ENDIAN||bytes.remaining()<4)throw new IllegalArgumentException("Invalid rounded tail");
            int count=bytes.getInt();
            if(count<1||count>MAX_ROWS||count>commands||bytes.remaining()!=count*ENTRY_BYTES)throw new IllegalArgumentException("Invalid rounded count");
            return count;
        }
        static float[] radii(ByteBuffer bytes,int width,int height){
            if(bytes.order()!=ByteOrder.LITTLE_ENDIAN||bytes.remaining()<32||width<1||width>MAX_AXIS||height<1||height>MAX_AXIS||(long)width*height>MAX_AREA)throw new IllegalArgumentException("Invalid rounded geometry");
            int w=width*SUBPIXELS,h=height*SUBPIXELS;
            int[] r=new int[8];
            boolean nonzero=false;
            for(int i=0;i<8;i+=2){
                int x=bytes.getInt(),y=bytes.getInt();
                if(x<0||x>w||y<0||y>h||(x==0)!=(y==0))throw new IllegalArgumentException("Invalid rounded radius");
                r[i]=x;r[i+1]=y;nonzero|=x!=0;
            }
            if(!nonzero||r[0]+r[2]>w||r[4]+r[6]>w||r[1]+r[7]>h||r[3]+r[5]>h)throw new IllegalArgumentException("Unnormalized rounded radius");
            float[] result=new float[8];
            for(int i=0;i<8;i++)result[i]=r[i]/(float)SUBPIXELS;
            return result;
        }
    }
}
