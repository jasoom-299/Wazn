#!/bin/bash
# Builds wazn-clip.exe (a reduced FFmpeg) on Linux. Run it in an empty folder.
# Needs: gcc-mingw-w64-x86-64-posix g++-mingw-w64-x86-64-posix mingw-w64-tools nasm cmake pkg-config git make
# The result is ffb/ffmpeg.exe; rename it to wazn-clip.exe.
set -e
get() { [ -d "$1" ] || { git init -q "$1"; git -C "$1" fetch -q --depth 1 "$2" "$3"; git -C "$1" checkout -q FETCH_HEAD; }; }
get ffmpeg         https://github.com/FFmpeg/FFmpeg 74e4393595cf2b5857f0da925c4e0dd74ea306e5          # n9.1
get x264           https://github.com/mirror/x264 31e19f92f00c7003fa115047ce50978bc98c3a0d
get libvpl         https://github.com/intel/libvpl 614c133fb0996eb3058af8ad297cbe7c8db01b31           # v2.18.0
get amf            https://github.com/GPUOpen-LibrariesAndSDKs/AMF 57ee0cfb0e1a08d9041f77435653794c1b012be0 # v1.5.3
get nv-codec-headers https://github.com/FFmpeg/nv-codec-headers 833faee5f7b8d3f56444347c587f4aed11ee213f # sdk/11.1
P=$PWD/w64; mkdir -p $P
export PKG_CONFIG_LIBDIR=$P/lib/pkgconfig PKG_CONFIG_PATH=
make -C nv-codec-headers PREFIX=$P install >/dev/null
mkdir -p $P/include/AMF && cp -r amf/amf/public/include/* $P/include/AMF/
# x264
cd x264 && ./configure --host=x86_64-w64-mingw32 --cross-prefix=x86_64-w64-mingw32- --prefix=$P --enable-static --disable-cli --disable-opencl --bit-depth=8 >/tmp/x264.log 2>&1 && make -j2 >>/tmp/x264.log 2>&1 && make install >>/tmp/x264.log 2>&1; cd ..
echo x264 ok
# vpl
cat > /tmp/mingw.cmake <<'C'
set(CMAKE_SYSTEM_NAME Windows)
set(CMAKE_SYSTEM_PROCESSOR AMD64)
set(CMAKE_C_COMPILER x86_64-w64-mingw32-gcc-posix)
set(CMAKE_CXX_COMPILER x86_64-w64-mingw32-g++-posix)
set(CMAKE_RC_COMPILER x86_64-w64-mingw32-windres)
C
cmake -S libvpl -B libvpl/b -DCMAKE_TOOLCHAIN_FILE=/tmp/mingw.cmake -DCMAKE_BUILD_TYPE=Release -DBUILD_SHARED_LIBS=OFF -DBUILD_TESTS=OFF -DBUILD_EXAMPLES=OFF -DINSTALL_EXAMPLES=OFF -DCMAKE_INSTALL_PREFIX=$P >/tmp/vpl.log 2>&1
cmake --build libvpl/b -j2 >>/tmp/vpl.log 2>&1 && cmake --install libvpl/b >>/tmp/vpl.log 2>&1
echo vpl ok; cat $P/lib/pkgconfig/vpl.pc
mkdir -p ffb && cd ffb
../ffmpeg/configure --prefix=$P --arch=x86_64 --target-os=mingw32 --cross-prefix=x86_64-w64-mingw32- --cc=x86_64-w64-mingw32-gcc-posix --cxx=x86_64-w64-mingw32-g++-posix --pkg-config=pkg-config --pkg-config-flags=--static \
 --enable-gpl --enable-version3 --disable-everything --disable-doc --disable-ffplay --disable-ffprobe --disable-network --disable-debug \
 --enable-d3d11va --enable-ffnvcodec --enable-nvenc --enable-amf --enable-libvpl --enable-mediafoundation --enable-libx264 \
 --enable-indev=gdigrab,lavfi \
 --enable-filter=ddagrab,scale_d3d11,vpp_qsv,hwdownload,hwupload,hwmap,format,scale,fps,aresample,aformat,pan,amix,volume,null,anull,testsrc2,sine,trim,atrim,setpts,asetpts,color,anullsrc,split,asplit,concat,thumbnail,crop,pad,loudnorm,afade,fade,channelsplit,amerge \
 --enable-encoder=h264_nvenc,hevc_nvenc,av1_nvenc,h264_amf,hevc_amf,av1_amf,h264_qsv,hevc_qsv,av1_qsv,h264_mf,hevc_mf,libx264,aac,mjpeg,png,wrapped_avframe,pcm_s16le,pcm_f32le,rawvideo \
 --enable-decoder=h264,hevc,aac,mp3float,vorbis,opus,flac,alac,wmav2,wmav1,pcm_f32le,pcm_s16le,pcm_s16be,pcm_s24le,pcm_s32le,pcm_u8,adpcm_ms,adpcm_ima_wav,mjpeg,png,rawvideo,bmp,wrapped_avframe \
 --enable-muxer=mpegts,mp4,mov,matroska,image2,null,wav,rawvideo,pcm_f32le \
 --enable-demuxer=mpegts,mov,matroska,mp3,ogg,flac,aac,asf,aiff,pcm_f32le,pcm_s16le,wav,concat,image2 \
 --enable-parser=h264,hevc,aac,aac_latm,mpegaudio,vorbis,opus,flac,mjpeg,png --enable-bsf=h264_mp4toannexb,hevc_mp4toannexb,aac_adtstoasc,extract_extradata,dump_extra,null,h264_metadata,hevc_metadata \
 --enable-protocol=file,pipe --extra-cflags="-I$P/include" --extra-ldflags="-L$P/lib -static -static-libgcc -static-libstdc++" --extra-libs="-lstdc++" > /tmp/ffconf.log 2>&1 || { tail -20 /tmp/ffconf.log; exit 1; }
make -j2 ffmpeg.exe > /tmp/ffmake.log 2>&1 || { tail -20 /tmp/ffmake.log; exit 1; }
ls -la ffmpeg.exe
echo ffmpeg ok
