package tech.spacecorps.browser;

import java.nio.charset.StandardCharsets;
import java.util.regex.Pattern;

// Only immutable packaged CI metadata. No file path, URL or authority.
final class PreviewIdentity {
    static final int MAX_BYTES=128;
    private static final Pattern SHA=Pattern.compile("[0-9a-f]{40}");
    private static final Pattern RUN=Pattern.compile("[1-9][0-9]{0,19}");
    private static final Pattern ATTEMPT=Pattern.compile("[1-9][0-9]{0,9}");
    private static final Pattern VERSION=Pattern.compile("(0|[1-9][0-9]*)\\.(0|[1-9][0-9]*)\\.(0|[1-9][0-9]*)");
    private final String version,sha,run,attempt;
    private PreviewIdentity(String version,String sha,String run,String attempt){
        this.version=version;this.sha=sha;this.run=run;this.attempt=attempt;
    }
    static PreviewIdentity parse(byte[] value,String actualVersion){
        if(value==null||value.length==0||value.length>MAX_BYTES||actualVersion==null)return null;
        for(byte b:value)if(b!=10&&(b<32||b>126))return null;
        String[] parts=new String(value,StandardCharsets.US_ASCII).split("\\n",-1);
        if(parts.length!=5||!parts[4].isEmpty()||parts[0].length()>16||
                !VERSION.matcher(parts[0]).matches()||!parts[0].equals(actualVersion)||
                !SHA.matcher(parts[1]).matches()||!RUN.matcher(parts[2]).matches()||
                !ATTEMPT.matcher(parts[3]).matches())return null;
        return new PreviewIdentity(parts[0],parts[1],parts[2],parts[3]);
    }
    String message(){
        return "Space Browser "+version+" · CI TEST ONLY\nBuild "+sha.substring(0,12)+
                "\nCI run "+run+" attempt "+attempt+
                "\nTemporary CI signing key. Another build may require uninstalling this app and losing local app data.";
    }
}
