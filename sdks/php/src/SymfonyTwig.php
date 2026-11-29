<?php

declare(strict_types=1);

namespace Glint;

use Twig\Profiler\Profile;

// Required by Symfony::twig() only when Twig is loaded.

/**
 * Twig's profiler hooks, used only to see a template start: the first template rendered in a
 * phase starts the "render <name>" phase (Symfony::rendering()). Nothing is timed or kept.
 */
final class TwigMarks extends \Twig\Extension\ProfilerExtension
{
    public function __construct()
    {
        parent::__construct(new Profile());
    }

    public function enter(Profile $profile): void
    {
        try {
            if ($profile->isTemplate()) {
                Symfony::rendering($profile->getTemplate());
            }
        } catch (\Throwable) {
            // never break a render
        }
    }

    public function leave(Profile $profile): void
    {
    }
}
