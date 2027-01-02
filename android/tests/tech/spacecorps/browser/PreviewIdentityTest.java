package tech.spacecorps.browser;

import java.nio.charset.StandardCharsets;

final class PreviewIdentityTest {
    private static byte[] ascii(String s){return s.getBytes(StandardCharsets.US_ASCII);}
    private static void is(boolean value){if(!value)throw new AssertionError("preview identity");}
    public static void main(String[] args){
        String fixture="0.1.2\n0123456789abcdef0123456789abcdef01234567\n53344929690\n2\n";
        PreviewIdentity build=PreviewIdentity.parse(ascii(fixture),"0.1.2");
        is(build!=null&&build.message().contains("Space Browser 0.1.2 · CI TEST ONLY")&&
                build.message().contains("Build 0123456789ab")&&
                build.message().contains("CI run 53344929690 attempt 2"));
        is(PreviewIdentity.parse(null,"0.1.2")==null);
        is(PreviewIdentity.parse(ascii(fixture),"0.1.3")==null);
        is(PreviewIdentity.parse(new byte[129],"0.1.2")==null);
        for(String invalid:new String[]{fixture+"x",fixture.replace("53344929690","0"),
                fixture.replace("\n2\n","\n02\n"),fixture.replace("abcdef","ABCDEF"),
                fixture.replace("\n","\r\n"),fixture.replace("0.1.2","00.1.2")})
            is(PreviewIdentity.parse(ascii(invalid),"0.1.2")==null);
        System.out.println("PASS: preview identity exact, missing, malformed, version and byte bounds");
    }
}
