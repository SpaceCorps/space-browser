package tech.spacecorps.browser;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;

/** Bounded v5 paint dimensions; neither page extent changes the CSS viewport. */
final class PaintHeader {
    static final int MAGIC=0x53424131, VERSION=5, BYTES=40, MAX_EXTENT=32000;
    final int page,width,height,pageWidth,pageHeight,count,linkCount,flags;
    PaintHeader(ByteBuffer bytes,int expectedPage,int expectedWidth,int expectedHeight,int maxCommands,int maxLinks){
        if(bytes.order()!=ByteOrder.LITTLE_ENDIAN||bytes.remaining()<BYTES||bytes.getInt()!=MAGIC||bytes.getInt()!=VERSION)throw new IllegalArgumentException("Unsupported paint packet");
        page=bytes.getInt();width=bytes.getInt();height=bytes.getInt();pageHeight=bytes.getInt();count=bytes.getInt();linkCount=bytes.getInt();flags=bytes.getInt();pageWidth=bytes.getInt();
        if(page!=expectedPage||width!=expectedWidth||height!=expectedHeight||width<160||width>1600||height<64||height>1600||pageWidth<width||pageWidth>MAX_EXTENT||pageHeight<height||pageHeight>MAX_EXTENT||count<1||count>maxCommands||linkCount<0||linkCount>maxLinks||(flags&~127)!=0)throw new IllegalArgumentException("Invalid paint header");
    }
}
