package dev.horizonlab.parity;
// Original developer probe: validate our packet payloads using the installed client codec.
import java.nio.file.*;
import net.minecraft.SharedConstants;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.dialog.Dialog;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.NbtOps;
public class LeafDialogProbe {
  public static void main(String[] args) throws Exception {
    SharedConstants.tryDetectVersion();
    Bootstrap.bootStrap();
    int count=0;
    try (var files = Files.list(Path.of(args[0]))) {
      for (Path path : files.filter(p -> p.toString().endsWith(".nbt")).sorted().toList()) {
        var result = Dialog.DIRECT_CODEC.parse(NbtOps.INSTANCE, NbtIo.read(path));
        if (result.error().isPresent()) throw new IllegalArgumentException(path + ": " + result.error().get().message());
        count++;
      }
    }
    if (count == 0) throw new IllegalArgumentException("No dialog NBT payloads found");
    System.out.println("PASS 26.3 Dialog.DIRECT_CODEC decoded " + count + " actual inline dialog NBT payloads");
  }
}
