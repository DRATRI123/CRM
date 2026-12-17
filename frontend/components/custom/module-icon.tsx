import {
  Box,
  Briefcase,
  Building,
  Calendar,
  Car,
  Clipboard,
  FileText,
  FlaskConical,
  Gift,
  Globe,
  GraduationCap,
  Hammer,
  HeartPulse,
  House,
  Leaf,
  MapPin,
  Package,
  Pill,
  ShoppingBag,
  Stethoscope,
  Tag,
  Truck,
  Users,
  Wrench,
  type LucideIcon,
} from "lucide-react";

import { cn } from "@/lib/cn";

export const moduleIcons: Record<string, LucideIcon> = {
  box: Box,
  briefcase: Briefcase,
  building: Building,
  calendar: Calendar,
  car: Car,
  clipboard: Clipboard,
  "file-text": FileText,
  flask: FlaskConical,
  gift: Gift,
  globe: Globe,
  "graduation-cap": GraduationCap,
  hammer: Hammer,
  "heart-pulse": HeartPulse,
  home: House,
  leaf: Leaf,
  "map-pin": MapPin,
  package: Package,
  pill: Pill,
  "shopping-bag": ShoppingBag,
  stethoscope: Stethoscope,
  tag: Tag,
  truck: Truck,
  users: Users,
  wrench: Wrench,
};

/** A module's icon on a tile of its colour. */
export function ModuleIcon({ icon, color, size = "md" }: { icon: string; color: string; size?: "sm" | "md" | "lg" }) {
  const Icon = moduleIcons[icon] ?? Box;
  return (
    <span
      className={cn(
        "grid shrink-0 place-items-center rounded-lg text-white shadow-[inset_0_1px_0_rgb(255_255_255/0.18)]",
        size === "sm" ? "size-7" : size === "lg" ? "size-12" : "size-9",
      )}
      style={{ backgroundColor: color }}
      aria-hidden
    >
      <Icon className={size === "sm" ? "size-3.5" : size === "lg" ? "size-6" : "size-[18px]"} />
    </span>
  );
}
